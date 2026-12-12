<script setup lang="ts">
import { ref } from 'vue'
import {
  AppleButton,
  AppleCard,
  AppleDrawer,
  AppleLink,
  AppleSegmentedControl,
  AppleSwitch,
  AppleTabs,
  AppleTag,
} from 'apptify'
import type { Save, Settings } from '../client'
import AdvancedSettings from '../AdvancedSettings.vue'
import { IconDownload, IconSparkles } from './Icons'

const open = defineModel<boolean>({ required: true })

defineProps<{
  settings: Settings
  save: Save
  checkingUpdate: boolean
  updateFeedback: string
  version: string
}>()

const emit = defineEmits<{
  checkUpdates: []
  openIntro: []
}>()

const tab = ref<'general' | 'advanced'>('general')
const advancedOpen = ref(false)

const tabs = [
  { label: '常规设置', value: 'general' },
  { label: '高级网络', value: 'advanced' },
]

const themes = [
  { value: 'auto', label: '跟随系统' },
  { value: 'light', label: '浅色' },
  { value: 'dark', label: '深色' },
]

function reopenIntro() {
  open.value = false
  emit('openIntro')
}
</script>

<template>
  <AppleDrawer
    :model-value="open"
    class="settings-drawer"
    title="设置"
    placement="right"
    :width="500"
    :show-footer="false"
    @close="open = false"
  >
    <AppleTabs v-model="tab" :items="tabs" label="设置分类">
      <template #panel-general>
        <div class="general-stack">
          <AppleCard class="settings-card" shadow="static">
            <div class="settings-card-head">
              <h3>自动认证</h3>
            </div>

            <div class="settings-rows">
              <AppleSwitch
                label="断网自动认证"
                hint="检测到校园网掉线时自动尝试登录"
                :model-value="settings.autoAuthEnabled"
                @change="v => save({ autoAuthEnabled: v })"
              />
            </div>
          </AppleCard>

          <AppleCard class="settings-card" shadow="static">
            <div class="settings-card-head">
              <div class="settings-card-title-row">
                <h3>系统与外观</h3>
                <AppleTag v-if="settings.startOnLogin" tone="success">已启用自启</AppleTag>
              </div>
              <p>配置开机启动习惯与界面配色主题。</p>
            </div>

            <div class="settings-rows">
              <AppleSwitch
                label="开机自动启动"
                hint="推荐开启：开机后静默驻留托盘并保持校园网在线"
                :model-value="settings.startOnLogin"
                @change="v => save({ startOnLogin: v })"
              />
              <div class="settings-divider" />
              <AppleSegmentedControl
                label="界面主题"
                :items="themes"
                :model-value="settings.theme"
                @change="v => save({ theme: v as Settings['theme'] })"
              />
            </div>
          </AppleCard>

          <AppleCard class="settings-card" shadow="static">
            <div class="settings-card-head">
              <h3>更新与引导</h3>
              <p>保持客户端为最新版本，或随时重新进入初始引导。</p>
            </div>

            <div class="settings-rows">
              <AppleSwitch
                label="自动检查更新"
                hint="发现新版本时通过弹窗与系统通知提醒"
                :model-value="settings.autoUpdate"
                @change="v => save({ autoUpdate: v })"
              />
              <div class="settings-divider" />
              <div class="about-row">
                <div class="about-version">
                  <strong>BJUT 校园网自动认证</strong>
                  <span class="tabular">当前版本 V{{ version }}</span>
                </div>
                <AppleButton
                  variant="borderless"
                  size="small"
                  :icon="IconDownload"
                  :loading="checkingUpdate"
                  :disabled="checkingUpdate"
                  @click="emit('checkUpdates')"
                >
                  {{ updateFeedback === '✓' ? '已检查' : '检查更新' }}
                </AppleButton>
              </div>
              <div class="settings-divider" />
              <div class="about-row">
                <div class="about-version">
                  <strong>新手引导</strong>
                  <span>重新核对账号凭证与开机自启建议</span>
                </div>
                <AppleLink as="button" class="intro-link" @click="reopenIntro">
                  <IconSparkles :size="15" />
                  <span>重新查看</span>
                </AppleLink>
              </div>
            </div>
          </AppleCard>
        </div>
      </template>

      <template #panel-advanced>
        <AppleButton variant="borderless" @click="advancedOpen = true">打开高级设置</AppleButton>
        <AdvancedSettings v-model="advancedOpen" :settings="settings" :save="save" />
      </template>
    </AppleTabs>
  </AppleDrawer>
</template>

<style scoped>
.general-stack {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.settings-card {
  border-radius: 18px;
}

.settings-card :deep(> .apple-card__body) {
  padding: 14px 16px 16px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.settings-card-head h3 {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: var(--apple-text);
}

.settings-card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.settings-card-head p {
  margin: 4px 0 0;
  font-size: 12px;
  line-height: 1.55;
  color: var(--apple-secondary);
}

.settings-rows {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.settings-divider {
  height: 1px;
  background: color-mix(in srgb, var(--apple-border) 50%, transparent);
}

.about-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.about-version {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.about-version strong {
  font-size: 14px;
  font-weight: 550;
  color: var(--apple-text);
}

.about-version span {
  font-size: 12px;
  color: var(--apple-secondary);
}

.intro-link {
  font-size: 13px;
  min-height: 36px;
  white-space: nowrap;
}
</style>
