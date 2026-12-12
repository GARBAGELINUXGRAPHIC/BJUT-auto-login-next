<script setup lang="ts">
import { computed, nextTick, ref, useId } from 'vue'
import { AppleButton, AppleDialog, AppleInput, AppleSelect } from 'apptify'
import { hasCredentials, type Accounts, type Credentials } from '../client'
import { IconPlus, IconTrash, IconUser } from './Icons'
import { IconUserCog } from '@tabler/icons-vue'

const props = defineProps<{
  accounts: Accounts | null
  loading: boolean
  busy: boolean
  saveAccounts: (value: Accounts) => Promise<boolean>
}>()

const open = ref(false)
const saving = ref(false)
const error = ref('')
const formId = useId()
const rows = ref<(Credentials & { id: number })[]>([])
const selected = ref<number | null>(null)
let rowId = 0

const options = computed(() => props.accounts?.entries.map((entry, value) => ({
  value,
  label: entry.username.trim() || '学号待补全',
  disabled: !hasCredentials(entry),
})) ?? [])

function select(value: string | number) {
  if (typeof value === 'number' && props.accounts && value !== props.accounts.selected) {
    return props.saveAccounts({ entries: props.accounts.entries, selected: value })
  }
}

function manage() {
  if (!props.accounts) return
  rows.value = props.accounts.entries.map(entry => ({ ...entry, id: ++rowId }))
  selected.value = rows.value[props.accounts.selected ?? -1]?.id ?? null
  error.value = ''
  open.value = true
}

async function add() {
  const id = ++rowId
  rows.value.push({ id, username: '', password: '' })
  selected.value ??= id
  error.value = ''
  await nextTick()
  document.getElementById(formId + '-username-' + id)?.focus()
}

function remove(id: number) {
  rows.value = rows.value.filter(row => row.id !== id)
  if (selected.value === id) selected.value = rows.value[0]?.id ?? null
  error.value = ''
}

async function submit() {
  if (saving.value) return
  const entries = rows.value.map(({ username, password }) => ({ username: username.trim(), password }))
  if (entries.some(entry => !hasCredentials(entry))) {
    error.value = '请填写每个账号的学号和密码。'
    return
  }
  if (new Set(entries.map(entry => entry.username)).size !== entries.length) {
    error.value = '学号重复，请检查后再保存。'
    return
  }
  const index = rows.value.findIndex(row => row.id === selected.value)
  saving.value = true
  try {
    if (await props.saveAccounts({ entries, selected: index < 0 ? null : index })) open.value = false
    else error.value = '保存账号失败，请重试。'
  } finally { saving.value = false }
}
</script>

<template>
  <div class="account-picker">
    <AppleSelect size="m" aria-label="校园网账号" :items="options" :model-value="accounts?.selected ?? null"
      :placeholder="accounts ? '请先添加账号' : loading ? '正在读取账号…' : '账号读取失败'"
      :disabled="busy || !options.length" @change="select" />
    <AppleButton size="m" variant="borderless" :disabled="busy || !accounts" @click="manage" :icon="IconUserCog">管理</AppleButton>
  </div>

  <AppleDialog v-model="open" size="m" class="campus-dialog account-dialog" title="管理校园网账号" :width="560"
    :loading="saving" @after-close="!open && (rows = [])">
    <template #title><IconUser />管理校园网账号</template>
    <form :id="formId" class="account-form dialog-section" novalidate @submit.prevent="submit" @input="error = ''">
      <div v-if="!rows.length" class="account-empty">
        <IconUser :size="28" />
        <p>还没有保存账号</p>
      </div>
      <div v-else class="account-columns" aria-hidden="true"><span>学号</span><span>密码</span></div>
      <div v-for="(row, i) in rows" :key="row.id" class="account-row" role="group" :aria-label="'校园网账号 ' + (i + 1)">
        <AppleInput :id="formId + '-username-' + row.id" v-model="row.username" size="m" aria-label="学号" placeholder="学号"
          autocomplete="off" spellcheck="false" :disabled="saving" />
        <AppleInput v-model="row.password" size="m" aria-label="密码" placeholder="密码" type="password" autocomplete="off" :disabled="saving" />
        <AppleButton class="account-delete" size="m" variant="borderless" :icon="IconTrash" icon-only
          :label="'删除账号 ' + (row.username.trim() || i + 1)" :disabled="saving" @click="remove(row.id)" />
      </div>
      <p v-if="error" class="dialog-error" role="alert">{{ error }}</p>
      <AppleButton class="account-add" type="button" size="m" variant="borderless" :icon="IconPlus" :disabled="saving" @click="add">添加账号</AppleButton>
    </form>
    <template #footer>
      <AppleButton size="m" variant="borderless" :disabled="saving" @click="open = false">取消</AppleButton>
      <AppleButton size="m" type="submit" :form="formId" :loading="saving">保存</AppleButton>
    </template>
  </AppleDialog>
</template>

<style scoped>
.account-picker { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 10px; }
.account-form { display: grid; gap: 10px; }
.account-row, .account-columns { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.15fr) 36px; align-items: center; gap: 10px; }
.account-columns { font-weight: 600; }
.account-add { width: 100%; color: var(--apple-accent); }
.account-delete { color: var(--apple-secondary); }
.account-delete:hover { color: var(--apple-danger); }
.account-empty { text-align: center; padding: 14px 0; color: var(--apple-secondary); }
.account-empty p { margin: 4px 0 0; }
@media (max-width: 30rem) {
  .account-columns { display: none; }
  .account-row { grid-template-columns: minmax(0, 1fr) 36px; gap: 6px; }
  .account-delete { grid-column: 2; grid-row: 1 / 3; }
  .account-row + .account-row { padding-top: 10px; border-top: 1px solid var(--apple-border); }
}
</style>
