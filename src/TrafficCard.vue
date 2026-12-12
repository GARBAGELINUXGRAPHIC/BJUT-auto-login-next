<script setup lang="ts">
import { computed } from 'vue'
import { AppleButton, AppleCard, AppleProgress } from 'apptify'
import { clockTime, type TrafficSnapshot } from './client'
import { IconChart, IconRefresh } from './components/Icons'

const props = defineProps<{ traffic: TrafficSnapshot | null; loading?: boolean; result?: string }>()
defineEmits<{ refresh: [] }>()
const data = computed(() => props.traffic?.data)
function bytes(value?: string) {
  const match = value?.trim().match(/([\d.]+)\s*(TB|GB|MB|KB|B)?/i)
  if (!match) return NaN
  return parseFloat(match[1]) * 1024 ** ['B', 'KB', 'MB', 'GB', 'TB'].indexOf((match[2] || 'B').toUpperCase())
}
const percent = computed(() => {
  const used = bytes(data.value?.usedTraffic), total = bytes(data.value?.totalTraffic)
  return Number.isFinite(used) && Number.isFinite(total) && total > 0 ? 100 * Math.max(0, used / total) : null
})
</script>

<template>
  <AppleCard class="panel traffic-card apple-glass" shadow="static" size="s">
    <template #title>
      <IconChart class="panel-icon" /><h3>流量信息</h3>
      <AppleButton size="m" variant="borderless" :icon="IconRefresh" aria-label="刷新流量信息"
        :loading="loading" :data-result="result" @click="$emit('refresh')">刷新</AppleButton>
    </template>
    <div class="traffic-content">
      <div class="traffic-ring">
        <AppleProgress size="s" label="本月已用流量" :model-value="percent ?? 0" :indeterminate="percent === null"
          :style="{ '--traffic-percent': Math.min(100, percent ?? 0) }" />
        <div class="ring-caption" aria-hidden="true">
          <strong>{{ percent === null ? '—' : percent.toFixed(0) + '%' }}</strong>
          <span v-if="percent !== null">已用</span>
        </div>
      </div>
      <div class="legend">
        <dl class="traffic-values">
          <div><dt><i class="used"></i>本月已用流量</dt><dd>{{ data?.usedTraffic || 'Unknown' }}</dd></div>
          <div><dt><i class="total"></i>本月套餐总量</dt><dd>{{ data?.totalTraffic || 'Unknown' }}</dd></div>
          <div><dt><i class="balance"></i>剩余余额</dt><dd>{{ data?.balance || 'Unknown' }}</dd></div>
        </dl>
        <p class="traffic-updated">上次更新：{{ clockTime(traffic?.updatedAt) }}</p>
      </div>
    </div>
  </AppleCard>
</template>
