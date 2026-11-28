<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { AppleButton, AppleDialog, AppleInput, AppleSegmentedControl } from 'apptify'
import type { Settings, Service, Save } from './client'
const open = defineModel<boolean>({ required: true })
const props = defineProps<{ settings: Settings; save: Save }>()
const services: { value: Service; label: string }[] = [
  { value: 'sushe', label: '宿舍' }, { value: 'lgn', label: 'lgn' },
  { value: 'lgn6', label: 'lgn6' }, { value: 'wlgn', label: 'wlgn' },
]
function isDomain(address: string) {
  const host = address.includes('://') ? new URL(address).hostname : address
  return !host.includes(':') && !/^\d+\.\d+\.\d+\.\d+$/.test(host)
}
const addressGroups = computed(() => Object.fromEntries(services.map(({ value: key }) => [
  key, props.settings.addressGroups[key]
    .map(address => ({ address, domain: isDomain(address) }))
    .sort((a, b) => Number(b.domain) - Number(a.domain)),
])))
const editing = ref<Partial<Record<Service, string>>>({})
const adding = ref<Partial<Record<Service, boolean>>>({})
const addFields: Partial<Record<Service, InstanceType<typeof AppleInput> | null>> = {}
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
    adding.value = {}
    inputs.value = {}
    groupErrors.value = {}
  }
})
async function saveField<K extends keyof Settings>(key: K, value: Settings[K]) {
  await props.save({ [key]: value })
}
function edit(key: Service, address: string) {
  if (saving.value[key] || editing.value[key] === address) return
  delete adding.value[key]
  editing.value[key] = address
  inputs.value[key] = address
  delete groupErrors.value[key]
}
function reset(key: Service) {
  delete editing.value[key]
  delete adding.value[key]
  delete inputs.value[key]
  delete groupErrors.value[key]
}
function closeOnBlur(key: Service, event: FocusEvent) {
  const form = event.currentTarget as HTMLFormElement
  if (form.contains(event.relatedTarget as Node | null) || saving.value[key]) return
  reset(key)
}
async function add(key: Service) {
  reset(key)
  adding.value[key] = true
  await nextTick()
  addFields[key]?.focus()
}
function closeDialog(_value: unknown, reason: string) {
  if (reason === 'escape') {
    const group = document.activeElement?.closest<HTMLElement>('.address-group')
    const key = services.find(service => service.value === group?.dataset.service)?.value
    if (key && (editing.value[key] || adding.value[key])) {
      reset(key)
      return
    }
  }
  open.value = false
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
  if (saving.value[key]) return
  const value = inputs.value[key]?.trim()
  const previous = editing.value[key]
  if (!value) return
  const focused = document.activeElement as HTMLElement | null
  if (await changeGroup(key, g => previous ? g.map(a => a === previous ? value : a) : [...g, value])) {
    reset(key)
  } else {
    await nextTick()
    // Disabling the field during save can move focus to the document body.
    if (document.activeElement === document.body && focused?.isConnected) focused.focus()
    else if (!focused?.closest('form')?.contains(document.activeElement)) reset(key)
  }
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
  <AppleDialog :model-value="open" class="campus-dialog settings-dialog" title="高级设置" :width="620" :show-footer="false" @close="closeDialog">
    <div class="advanced">
      <div class="segment-row">
        <span>认证模式</span>
        <AppleSegmentedControl aria-label="认证模式" :items="auth" :model-value="settings.authMode"
          :style="{ '--segment-count': auth.length, '--segment-index': auth.findIndex(item => item.value === settings.authMode) }"
          @change="v => saveField('authMode', v as Settings['authMode'])" />
      </div>
      <div class="segment-row">
        <span>日志等级</span>
        <AppleSegmentedControl aria-label="日志等级" :items="levels" :model-value="settings.logLevel"
          :style="{ '--segment-count': levels.length, '--segment-index': levels.findIndex(item => item.value === settings.logLevel) }"
          @change="v => saveField('logLevel', v as Settings['logLevel'])" />
      </div>

      <section class="address-groups" aria-labelledby="endpoints-title">
        <div class="address-heading">
          <h3 id="endpoints-title" class="section-title">认证端点(点击可直接编辑)</h3>
        </div>
        <div v-for="{ value: key, label } in services" :key="key" class="address-group" :data-service="key" role="group" :aria-label="label + ' 地址群组'">
          <strong>{{ label }}</strong>
          <div class="group-content">
            <div class="group-members">
              <form v-for="{ address } in addressGroups[key]" :key="address" class="address-pill"
                :class="{ 'is-editing': editing[key] === address }"
                @submit.prevent="submitAddress(key)" @focusout="closeOnBlur(key, $event)">
                <span class="address-measure" aria-hidden="true">{{ address }}</span>
                <AppleInput :model-value="editing[key] === address ? inputs[key] : address" :readonly="editing[key] !== address"
                  :aria-label="label + '地址 ' + address" aria-describedby="endpoints-hint" :disabled="saving[key]"
                  title="点击编辑；Enter 保存，Esc 或失焦取消" spellcheck="false" autocomplete="off"
                  @focus="edit(key, address)" @click="edit(key, address)" @update:model-value="value => inputs[key] = String(value)"
                  @keydown.esc.stop.prevent="reset(key)">
                  <template #suffix>
                    <AppleButton :type="editing[key] === address ? 'submit' : 'button'" icon-only class="address-action"
                      :label="(editing[key] === address ? '保存 ' : '删除 ') + address"
                      :disabled="saving[key] || (editing[key] === address && !inputs[key]?.trim())"
                      @mousedown.prevent
                      @click="editing[key] !== address && removeAddress(key, address)">
                      <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.8"
                        stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                        <path v-if="editing[key] === address" d="m5 12 4 4L19 6" />
                        <path v-else d="m7 7 10 10M7 17 17 7" />
                      </svg>
                    </AppleButton>
                  </template>
                </AppleInput>
              </form>
              <div class="address-add-slot" :class="{ 'is-open': adding[key] }">
                <Transition name="address-create">
                  <form v-if="adding[key]" class="address-pill address-new" @submit.prevent="submitAddress(key)" @focusout="closeOnBlur(key, $event)">
                    <AppleInput :ref="el => { addFields[key] = el as InstanceType<typeof AppleInput> | null }"
                      v-model="inputs[key]" :aria-label="'新增' + label + '地址'" :disabled="saving[key]"
                      placeholder="IP、域名或 URL" title="Enter 添加，Esc 或失焦取消" spellcheck="false" autocomplete="off"
                      @keydown.esc.stop.prevent="reset(key)">
                      <template #suffix>
                        <AppleButton type="submit" variant="primary" icon-only class="address-action"
                          :label="'确认添加' + label + '地址'" :disabled="saving[key] || !inputs[key]?.trim()" @mousedown.prevent>
                          <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8"
                            stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
                        </AppleButton>
                      </template>
                    </AppleInput>
                  </form>
                </Transition>
                <Transition name="address-toggle">
                  <AppleButton v-if="!adding[key]" variant="outline" icon-only class="address-add" :label="'添加' + label + '地址'"
                    :disabled="saving[key]" @click="add(key)">
                    <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.8"
                      stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
                  </AppleButton>
                </Transition>
              </div>
            </div>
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
          <AppleSegmentedControl label="后台检测方式" :items="modes" :model-value="settings.monitorMode"
            :style="{ '--segment-count': modes.length, '--segment-index': modes.findIndex(item => item.value === settings.monitorMode) }"
            @change="v => saveField('monitorMode', v as Settings['monitorMode'])" />
        </div>
        <p v-if="settings.monitorMode === 'tcp_keep_alive'" class="tip">利用 TCP Keep-alive 特性探测网络状态，更省流量更省电。</p>
      </div>
    </div>
  </AppleDialog>
</template>
