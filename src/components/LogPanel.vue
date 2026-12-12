<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { AppleButton, AppleCard, AppleEmpty, AppleTag, useApple } from 'apptify'
import { clockTime, type Entry, type Level } from '../client'
import { IconCopy, IconTrash } from './Icons'

const props = defineProps<{
  logs: Entry[]
  logLevel: Level
}>()

const emit = defineEmits<{
  clear: []
}>()

const apple = useApple()
const listRef = ref<HTMLElement>()

const levelNames: Record<Level, string> = {
  debug: '调试',
  info: '信息',
  warn: '警告',
  error: '错误',
}

const badgeLabel: Record<Level, string> = {
  debug: 'DBG',
  info: 'INF',
  warn: 'WRN',
  error: 'ERR',
}

const plainText = computed(() =>
  props.logs.map(e => `[${clockTime(e.at)}] [${e.level.toUpperCase()}] ${e.message}`).join('\n'),
)

watch(
  () => props.logs.at(-1)?.id,
  async () => {
    const el = listRef.value
    if (el && el.scrollHeight - el.scrollTop - el.clientHeight > 44) return
    await nextTick()
    if (listRef.value) listRef.value.scrollTop = listRef.value.scrollHeight
  },
)

async function copyLogs() {
  if (!props.logs.length) return
  try {
    await navigator.clipboard.writeText(plainText.value)
    apple.notify('运行日志已复制到剪贴板', { tone: 'success' })
  } catch {
    apple.notify('无法访问剪贴板，请直接选中日志复制', { tone: 'warning' })
  }
}
</script>

<template>
  <AppleCard class="log-card" shadow="static">
    <header class="log-head">
      <div class="log-title-wrap">
        <span class="log-kicker">实时诊断</span>
        <div class="log-title-row">
          <h2 class="log-title">运行日志</h2>
          <AppleTag tone="neutral" class="log-level-tag">{{ levelNames[logLevel] }}</AppleTag>
        </div>
      </div>

      <div class="log-actions">
        <AppleButton
          variant="borderless"
          size="small"
          icon-only
          :icon="IconCopy"
          label="复制日志"
          :disabled="!logs.length"
          @click="copyLogs"
        />
        <AppleButton
          variant="borderless"
          size="small"
          icon-only
          :icon="IconTrash"
          label="清空日志"
          :disabled="!logs.length"
          @click="emit('clear')"
        />
      </div>
    </header>

    <div ref="listRef" class="log-viewport" role="log" aria-label="运行日志" aria-live="polite">
      <ol v-if="logs.length" class="log-list">
        <li v-for="entry in logs" :key="entry.id" class="log-item" :class="`is-${entry.level}`">
          <time class="log-time tabular">{{ clockTime(entry.at) }}</time>
          <span class="log-badge" :class="`is-${entry.level}`">{{ badgeLabel[entry.level] }}</span>
          <span class="log-message">{{ entry.message }}</span>
        </li>
      </ol>
      <AppleEmpty v-else class="log-empty" title="暂无运行日志" description="后台检测、认证操作与网络变化都会记录在这里。" />
    </div>
  </AppleCard>
</template>

<style scoped>
.log-card {
  border-radius: 20px;
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 240px;
}

.log-card :deep(> .apple-card__body) {
  padding: 14px 16px 16px;
  display: flex;
  flex-direction: column;
  gap: 12px;
  flex: 1;
  min-height: 0;
}

.log-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-shrink: 0;
}

.log-kicker {
  display: block;
  font-size: 11px;
  font-weight: 600;
  color: var(--apple-secondary);
}

.log-title-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 2px;
}

.log-title {
  margin: 0;
  font-size: 17px;
  font-weight: 650;
  line-height: 1.3;
  color: var(--apple-text);
}

.log-level-tag {
  min-height: 22px;
  padding: 1px 8px;
  font-size: 11px;
}

.log-actions {
  display: flex;
  align-items: center;
  gap: 2px;
}

.log-viewport {
  flex: 1;
  min-height: 180px;
  max-height: 340px;
  overflow-y: auto;
  overscroll-behavior: contain;
  border-radius: 12px;
  border: 0;
  background: var(--apple-surface-alt);
  padding: 8px 10px;
  user-select: text;
}

.log-list {
  margin: 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.log-item {
  display: grid;
  grid-template-columns: auto auto minmax(0, 1fr);
  align-items: baseline;
  gap: 8px;
  padding: 4px 6px;
  border-radius: 6px;
  font-size: 12px;
  line-height: 1.55;
  transition: background-color var(--apple-fast);
}

.log-item:hover {
  background: var(--apple-hover);
}

.log-time {
  color: var(--apple-secondary);
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 11px;
  white-space: nowrap;
}

.log-badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 32px;
  padding: 0 5px;
  border-radius: 4px;
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.02em;
  background: color-mix(in srgb, var(--apple-secondary) 14%, transparent);
  color: var(--apple-secondary);
}

.log-badge.is-info {
  background: color-mix(in srgb, var(--apple-accent) 14%, transparent);
  color: var(--apple-accent);
}

.log-badge.is-warn {
  background: color-mix(in srgb, var(--apple-warning) 18%, transparent);
  color: color-mix(in srgb, var(--apple-warning) 80%, var(--apple-text));
}

.log-badge.is-error {
  background: color-mix(in srgb, var(--apple-danger) 16%, transparent);
  color: var(--apple-danger);
}

.log-message {
  color: var(--apple-text);
  overflow-wrap: anywhere;
}

.log-item.is-debug .log-message {
  color: var(--apple-secondary);
}

.log-item.is-error .log-message {
  color: var(--apple-danger);
}

.log-empty {
  padding: 28px 16px;
}

@media (min-width: 741px) {
  .log-viewport {
    max-height: none;
  }
}
</style>
