<script setup lang="ts">
import { nextTick, onMounted, ref } from 'vue'
import {
  AppleAutoSize,
  AppleButton,
  AppleCard,
  AppleForm,
  AppleInput,
  AppleLink,
  AppleSteps,
  AppleSwitch,
  AppleTransition,
} from 'apptify'
import type { Credentials, Save, Settings } from '../client'
import logo from '../assets/app-icon.png'
import {
  IconArrowLeft,
  IconArrowRight,
  IconCheck,
  IconLock,
  IconRocket,
  IconShieldCheck,
  IconUser,
} from './Icons'

const props = defineProps<{
  credentials: Credentials
  settings: Settings
  save: Save
  saveCredential: (value: Credentials) => Promise<boolean>
  canDismiss?: boolean
}>()

const emit = defineEmits<{
  complete: [{ startOnLogin: boolean }]
  dismiss: []
}>()

const step = ref(0)
const username = ref(props.credentials.username)
const password = ref(props.credentials.password)
const usernameError = ref('')
const passwordError = ref('')
const savingStep1 = ref(false)
const savingStep2 = ref(false)
const startOnLogin = ref(props.settings.startOnLogin)
const autoAuthEnabled = ref(props.settings.autoAuthEnabled)
const usernameField = ref<InstanceType<typeof AppleInput> | null>(null)

const stepItems = [
  { label: '校园网账号', value: 'credentials', description: '首次使用必填' },
  { label: '开机自启', value: 'autostart', description: '建议保持常驻' },
]

onMounted(async () => {
  await nextTick()
  usernameField.value?.focus()
})

async function submitCredentials() {
  usernameError.value = ''
  passwordError.value = ''
  const u = username.value.trim()
  if (!u) usernameError.value = '请输入学号'
  if (!password.value) passwordError.value = '请输入校园网密码'
  if (usernameError.value || passwordError.value) return

  savingStep1.value = true
  try {
    const ok = await props.saveCredential({ username: u, password: password.value })
    if (ok) {
      step.value = 1
    }
  } finally {
    savingStep1.value = false
  }
}

async function finishSetup() {
  savingStep2.value = true
  try {
    const saved = await props.save({
      startOnLogin: startOnLogin.value,
      autoAuthEnabled: autoAuthEnabled.value,
    })
    if (saved) emit('complete', { startOnLogin: startOnLogin.value })
  } finally {
    savingStep2.value = false
  }
}
</script>

<template>
  <main class="intro-shell">
    <div class="intro-frame">
      <div v-if="canDismiss" class="intro-topbar">
        <AppleLink size="s" as="button" @click="emit('dismiss')">返回主页</AppleLink>
      </div>

      <AppleCard class="intro-card" shadow="static" size="s">
        <header class="intro-header">
          <img class="intro-logo" :src="logo" alt="" width="48" height="48">
          <div class="intro-title-group">
            <span class="intro-eyebrow">BJUT NETWORK AUTOLOGIN</span>
            <h1>让校园网连接，<br><span>始终无感在线。</span></h1>
          </div>
        </header>

        <div class="intro-steps-wrap">
          <AppleSteps size="s" :model-value="step" :items="stepItems" label="初始设置步骤" />
        </div>

        <AppleAutoSize>
          <AppleTransition name="slide-x" mode="out-in">
            <section v-if="step === 0" key="step-credentials" class="intro-step" aria-label="填写校园网账号密码">
              <p class="intro-lead">首次进入请先配置校园网学号与密码，之后即可自动检测并完成认证。</p>

              <AppleForm class="intro-form" @submit="submitCredentials">
                <AppleInput
                  ref="usernameField"
                  v-model="username"
                  size="s"
                  name="username"
                  label="学号"
                  placeholder="请输入学号"
                  autocomplete="username"
                  :error="usernameError"
                  required
                  @update:model-value="usernameError = ''"
                >
                  <template #prefix><IconUser :size="16" /></template>
                </AppleInput>

                <AppleInput
                  v-model="password"
                  size="s"
                  name="password"
                  type="password"
                  label="密码"
                  placeholder="请输入校园网密码"
                  autocomplete="current-password"
                  :error="passwordError"
                  required
                  @update:model-value="passwordError = ''"
                >
                  <template #prefix><IconLock :size="16" /></template>
                </AppleInput>

                <div class="intro-security-note">
                  <IconShieldCheck :size="16" />
                  <span>凭证加密保存在本机，用于校园网认证。</span>
                </div>

                <div class="intro-actions intro-actions--end">
                  <AppleButton
                    size="s"
                    type="submit"
                    variant="borderless"
                    :icon="IconArrowRight"
                    :loading="savingStep1"
                    :disabled="savingStep1"
                  >
                    保存并继续
                  </AppleButton>
                </div>
              </AppleForm>
            </section>

            <section v-else key="step-autostart" class="intro-step" aria-label="建议开启开机自启">
              <div class="intro-recommend-box">
                <div class="intro-recommend-head">
                  <div class="intro-recommend-icon">
                    <IconRocket :size="20" />
                  </div>
                  <div class="intro-recommend-copy">
                    <div class="intro-recommend-title">
                      <h2>建议开启开机自启</h2>
                    </div>
                    <p>登录系统后自动在托盘静默运行，宿舍或教学区断网时自动完成校园网认证，无需每次手动打开。</p>
                  </div>
                </div>

                <div class="intro-switch-panel">
                  <AppleSwitch
                    v-model="startOnLogin"
                    size="s"
                    label="开机自动启动"
                    hint="开机后自动启动并常驻系统托盘"
                  />
                  <div class="intro-switch-divider" />
                  <AppleSwitch
                    v-model="autoAuthEnabled"
                    size="s"
                    label="断网自动认证"
                    hint="检测到校园网未连通时自动尝试重新登录"
                  />
                </div>
              </div>

              <p class="intro-footnote">以上选项也可在主页调整。</p>

              <div class="intro-actions">
                <AppleButton
                  size="s"
                  variant="borderless"
                  :icon="IconArrowLeft"
                  :disabled="savingStep2"
                  @click="step = 0"
                >
                  返回修改
                </AppleButton>
                <AppleButton
                  size="s"
                  variant="borderless"
                  :icon="IconCheck"
                  :loading="savingStep2"
                  :disabled="savingStep2"
                  @click="finishSetup"
                >
                  完成并开始使用
                </AppleButton>
              </div>
            </section>
          </AppleTransition>
        </AppleAutoSize>
      </AppleCard>
    </div>
  </main>
</template>

<style scoped>
.intro-shell {
  flex: 1;
  display: grid;
  place-items: center;
  padding: 24px 20px 32px;
  min-height: 100dvh;
}

.intro-frame {
  width: 100%;
  max-width: 520px;
}

.intro-topbar {
  display: flex;
  justify-content: flex-end;
  margin-bottom: 10px;
}

.intro-card {
  border-radius: 24px;
  padding: 12px;
}

.intro-card :deep(> .apple-card__body) {
  padding: 20px 22px 22px;
  display: flex;
  flex-direction: column;
  gap: 20px;
}

.intro-header {
  display: flex;
  align-items: center;
  gap: 16px;
}

.intro-logo {
  width: 48px;
  height: 48px;
  border-radius: 12px;
  flex-shrink: 0;
  box-shadow: 0 4px 14px rgb(0 0 0 / 12%);
}

.intro-title-group {
  min-width: 0;
}

.intro-eyebrow {
  display: block;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.04em;
  color: var(--apple-secondary);
  margin-bottom: 4px;
}

.intro-title-group h1 {
  margin: 0;
  font-size: 1.4rem;
  line-height: 1.3;
  color: var(--apple-text);
}

.intro-title-group h1 span {
  color: var(--apple-secondary);
}

.intro-steps-wrap {
  padding: 6px 8px 0;
}

.intro-step {
  display: flex;
  flex-direction: column;
  gap: 18px;
}

.intro-lead {
  margin: 0;
  line-height: 1.65;
  color: var(--apple-secondary);
}

.intro-form :deep(.apple-form__fields) {
  gap: 16px;
}

.intro-security-note {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 12px 14px;
  border-radius: 12px;
  background: var(--apple-surface-alt);
  color: var(--apple-secondary);
  line-height: 1.55;
}

.intro-security-note svg {
  flex-shrink: 0;
  margin-top: 1px;
  color: var(--apple-success);
}

.intro-recommend-box {
  display: flex;
  flex-direction: column;
  gap: 16px;
  padding: 18px;
  border-radius: 16px;

  background: color-mix(in srgb, var(--apple-accent) 4%, var(--apple-surface));
}

.intro-recommend-head {
  display: flex;
  align-items: flex-start;
  gap: 14px;
}

.intro-recommend-icon {
  width: 42px;
  height: 42px;
  border-radius: 12px;
  flex-shrink: 0;
  display: grid;
  place-items: center;
  background: color-mix(in srgb, var(--apple-accent) 12%, transparent);
  color: var(--apple-accent);
}

.intro-recommend-copy {
  min-width: 0;
  flex: 1;
}

.intro-recommend-title {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.intro-recommend-title h2 {
  margin: 0;
  font-size: 1rem;
  font-weight: 600;
  color: var(--apple-text);
}

.intro-recommend-copy p {
  margin: 6px 0 0;
  line-height: 1.6;
  color: var(--apple-secondary);
}

.intro-switch-panel {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px 14px;
  border-radius: 12px;
  background: var(--apple-surface);

}

.intro-switch-divider {
  height: 1px;
  margin: 4px 0;
  background: color-mix(in srgb, var(--apple-border) 50%, transparent);
}

.intro-footnote {
  margin: -4px 0 0;
  color: var(--apple-secondary);
}

.intro-actions {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding-top: 4px;
}

.intro-actions--end {
  justify-content: flex-end;
}

@media (max-width: 480px) {
  .intro-shell {
    padding: 14px 12px 24px;
  }

  .intro-card :deep(> .apple-card__body) {
    padding: 16px;
  }

  .intro-actions {
    flex-wrap: wrap;
  }
}
</style>
