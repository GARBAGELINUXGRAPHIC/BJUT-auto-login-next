<script setup lang="ts">
import { computed, nextTick, ref, useId } from 'vue'
import { AppleButton } from 'apptify'
import { IconCheck, IconPlus, IconX } from './Icons'
import type { Save, Service } from '../client'

const props = defineProps<{ service: Service; label: string; addresses: string[]; save: Save }>()
const newInputId = useId()
const editor = ref<{ original: string | null; draft: string } | null>(null)
const adding = computed(() => editor.value?.original === null)
const fields = computed(() => adding.value ? [...props.addresses, null] : props.addresses)
const saving = ref(false)
const error = ref('')

function edit(address: string | null) {
  if (saving.value || editor.value?.original === address) return
  editor.value = { original: address, draft: address ?? '' }
  error.value = ''
}
function updateDraft(event: Event) {
  if (!editor.value) return
  editor.value.draft = (event.target as HTMLInputElement).value
  error.value = ''
}
async function add() {
  edit(null)
  await nextTick()
  document.getElementById(newInputId)?.focus()
}
function cancel() {
  if (saving.value) return
  editor.value = null
  error.value = ''
}
function onBlur(address: string | null, event: FocusEvent) {
  if (editor.value?.original !== address) return
  if (!(event.currentTarget as HTMLElement).contains(event.relatedTarget as Node | null)) cancel()
}
async function change(update: (addresses: string[]) => string[]) {
  if (saving.value) return
  saving.value = true
  try {
    const key = props.service
    const ok = await props.save(s => ({ addressGroups: { ...s.addressGroups, [key]: update(s.addressGroups[key]) } }))
    if (ok) editor.value = null
    error.value = ok ? '' : '保存失败，请检查地址格式或重复项。'
  } finally {
    saving.value = false
  }
}
function submit() {
  if (!editor.value || saving.value) return
  const { original, draft } = editor.value
  const address = draft.trim()
  if (!address) return
  if (address === original) return cancel()
  if (props.addresses.includes(address)) {
    error.value = '该组已有此地址。'
    return
  }
  return change(group => original === null ? [...group, address] : group.map(a => a === original ? address : a))
}
</script>

<template>
  <div class="address-group" :data-service="service" role="group" :aria-label="label + ' 地址群组'">
    <span class="service-name">{{ label }}</span>
    <div class="group-members">
      <!-- Let Escape cancel the active field before Apptify dismisses the dialog. -->
      <form v-for="address in fields" :key="address ?? ''" class="address-pill"
        :class="{ 'is-editing': editor?.original === address, 'address-new': address === null }"
        :data-apple-popup-open="editor?.original === address || undefined"
        @submit.prevent="submit" @focusout="onBlur(address, $event)" @keydown.esc.stop.prevent="cancel">
        <div class="address-text">
          <span aria-hidden="true">{{ address }}</span>
          <input :id="address === null ? newInputId : undefined"
            :value="editor?.original === address ? editor.draft : address"
            :readonly="saving || editor?.original !== address" :placeholder="address === null ? 'IP、域名或 URL' : undefined"
            :aria-label="address === null ? '新增' + label + '地址' : label + '地址 ' + address"
            aria-describedby="endpoints-hint" :aria-invalid="!!error && editor?.original === address"
            :title="address ?? '输入地址后按 Enter 添加'"
            autocomplete="off" spellcheck="false" autocapitalize="off"
            @focus="edit(address)" @click="edit(address)" @input="updateDraft" />
        </div>
        <AppleButton v-if="editor?.original === address" type="submit" size="s" variant="borderless"
          icon-only :icon="IconCheck" class="address-action save-address" @mousedown.prevent
          :label="address === null ? '确认添加' + label + '地址' : '保存 ' + address"
          :disabled="saving || !editor.draft.trim()" />
        <AppleButton v-else size="s" variant="borderless" icon-only :icon="IconX" class="address-action remove-address"
          :label="'删除 ' + address" :disabled="saving" @mousedown.prevent
          @click="change(group => group.filter(a => a !== address))" />
      </form>
      <span v-if="!fields.length" class="tip">未配置地址</span>
    </div>
    <AppleButton v-if="!adding" size="s" variant="borderless" icon-only :icon="IconPlus" class="address-add"
      :label="'添加' + label + '地址'" :disabled="saving" @mousedown.prevent @click="add" />
    <p v-if="error" class="dialog-error" role="alert">{{ error }}</p>
  </div>
</template>

<style scoped>
.address-group {
  display: grid; grid-template-columns: 3rem minmax(0, 1fr) 30px;
  align-items: start; gap: 6px 10px; font-size: 14px;
}
.service-name { line-height: 30px; font-weight: 500; }
.group-members { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; min-height: 30px; }
.address-pill {
  display: flex; align-items: center; flex: none; min-width: min(7rem, 100%); max-width: 100%;
  box-sizing: border-box; height: 30px; border-radius: 9px; font-size: 13px;
  background: color-mix(in srgb, var(--primary) 8%, transparent);
  transition: box-shadow .15s, background-color .15s;
}
.address-pill.is-editing {
  background: var(--dialog-field);
  box-shadow: 0 0 0 1px var(--primary), 0 0 0 4px color-mix(in srgb, var(--primary) 12%, transparent);
}
.address-new { flex: 1 0 min(12rem, 100%); }
.group-members:has(.address-new) { grid-column: 2 / -1; }
.address-text { position: relative; min-width: 0; flex: auto; height: 100%; }
/* The saved text sets the width throughout an edit. Longer drafts scroll inside the input. */
.address-text span { display: block; padding-inline: 10px 4px; white-space: pre; visibility: hidden; overflow: hidden; }
.address-text input {
  position: absolute; inset: 0; width: 100%; min-width: 0; height: 100%; box-sizing: border-box;
  border: 0; outline: 0; background: transparent; padding: 0 4px 0 10px; color: inherit; font: inherit;
}
.address-text input[readonly] { cursor: text; text-overflow: ellipsis; }
.address-text input::placeholder { color: var(--apple-secondary); }
.address-action { flex: none; color: var(--apple-secondary); }
.address-action :deep(svg) { width: 15px; height: 15px; }
.remove-address:hover { color: var(--apple-danger); }
.address-add, .save-address { color: var(--apple-accent); }
.address-add { align-self: start; margin-top: 1px; background: color-mix(in srgb, var(--primary) 8%, transparent); }
.dialog-error { grid-column: 2 / -1; }
</style>
