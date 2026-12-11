<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { relaunch } from '@tauri-apps/plugin-process'
import { showShortToast } from '../../core/toast'

defineOptions({
  name: 'SetupProxy'
})

type ProxyMode = 'system' | 'manual' | 'direct'

interface ProxySettings {
  mode: ProxyMode
  url: string
}

interface ProxyTestResult {
  ok: boolean
  millis: number
  status?: number
  error?: string
}

const { t } = useI18n()
const router = useRouter()

// 移动端（Android/iOS）的 Rust 请求读不到系统代理，system 等同直连
const isMobile = isTauri() && /android|iphone|ipad|ipod/i.test(navigator.userAgent)
// Linux 桌面只读环境变量代理，不读桌面代理设置
const isLinux = isTauri() && /linux/i.test(navigator.userAgent) && !/android/i.test(navigator.userAgent)
// 平台默认模式：桌面跟随系统，移动端回到直连（与引入代理设置前的行为一致）
const platformDefaultMode: ProxyMode = isMobile ? 'direct' : 'system'
// 列表顺序即默认优先级；移动端没有系统代理可读，不展示 system
const modeOrder: ProxyMode[] = isMobile
  ? ['direct', 'manual']
  : ['system', 'direct', 'manual']

const mode = ref<ProxyMode>(platformDefaultMode)
const address = ref('')
const savedMode = ref<ProxyMode>(platformDefaultMode)
const savedAddress = ref('')
const loading = ref(true)
const testing = ref(false)
const saving = ref(false)
const testResult = ref<ProxyTestResult | null>(null)

const dirty = computed(
  () => mode.value !== savedMode.value || address.value.trim() !== savedAddress.value
)
const modeTip = computed(() => {
  if (mode.value === 'manual') return t('setup.proxyPage.modeManualTip')
  if (mode.value === 'direct') return t('setup.proxyPage.modeDirectTip')
  return t('setup.proxyPage.modeSystemTip')
})
const modeLabel = (value: ProxyMode) => {
  if (value === 'system') return t('setup.proxyPage.modeSystem')
  if (value === 'manual') return t('setup.proxyPage.modeManual')
  return t('setup.proxyPage.modeDirect')
}
const modeOptions = computed(() =>
  modeOrder.map((value) => ({ value, label: modeLabel(value) }))
)

const goBack = () => {
  router.back()
}

const applySettings = (settings: ProxySettings) => {
  // 优先级：显式保存的模式 > 平台默认；保存了当前平台不展示的模式（移动端的 system）时回落到平台默认
  const displayMode = modeOrder.includes(settings.mode) ? settings.mode : platformDefaultMode
  mode.value = displayMode
  address.value = settings.url
  savedMode.value = displayMode
  savedAddress.value = settings.url
}

onMounted(async () => {
  try {
    applySettings(await invoke<ProxySettings>('get_proxy_settings'))
  } catch (error) {
    console.error('读取代理设置失败:', error)
  } finally {
    loading.value = false
  }
})

async function testConnection() {
  const url = address.value.trim()
  if (mode.value === 'manual' && !url) {
    showShortToast(t('setup.proxyPage.invalidAddress'))
    return
  }
  testing.value = true
  testResult.value = null
  try {
    testResult.value = await invoke<ProxyTestResult>('test_proxy', {
      mode: mode.value,
      url
    })
  } catch (error) {
    testResult.value = { ok: false, millis: 0, error: String(error) }
  } finally {
    testing.value = false
  }
}

async function save() {
  const url = address.value.trim()
  if (mode.value === 'manual' && !url) {
    showShortToast(t('setup.proxyPage.invalidAddress'))
    return
  }
  saving.value = true
  try {
    applySettings(
      await invoke<ProxySettings>('set_proxy_settings', { mode: mode.value, url })
    )
    testResult.value = null
    showShortToast(
      isMobile
        ? t('setup.proxyPage.savedImmediate')
        : t('setup.proxyPage.savedNeedRestart')
    )
  } catch (error) {
    showShortToast(String(error))
  } finally {
    saving.value = false
  }
}

async function restartApp() {
  await relaunch()
}
</script>

<template>
  <div id="setupProxyView">
    <div class="topBar">
      <div class="goback" @click="goBack">
        <font-awesome-icon icon="fa-solid fa-angle-left" />
      </div>
      <div class="label">
        {{ t('setup.proxyPage.title') }}
      </div>
    </div>
    <!-- 内容区域 -->
    <div class="item2">
      <div class="label">{{ t('setup.proxyPage.mode') }}</div>
      <div class="modeGroup" role="radiogroup">
        <button
          v-for="option in modeOptions"
          :key="option.value"
          type="button"
          class="modeOption"
          :class="{ active: mode === option.value }"
          role="radio"
          :aria-checked="mode === option.value"
          :disabled="loading"
          @click="mode = option.value"
        >
          <span class="dot" aria-hidden="true"></span>
          <span class="modeText">{{ option.label }}</span>
        </button>
      </div>
      <div class="tips">
        <font-awesome-icon icon="fa-solid fa-circle-info" />
        {{ modeTip }}
      </div>
    </div>
    <div v-if="mode === 'manual'" class="item2">
      <div class="label">{{ t('setup.proxyPage.address') }}</div>
      <v-text-field
        v-model="address"
        class="input"
        :label="t('setup.proxyPage.addressPlaceholder')"
        color="#00796B"
        hide-details
        density="comfortable"
        variant="underlined"
        :disabled="loading"
        @keyup.enter="testConnection"
      ></v-text-field>
      <div class="tips">
        <font-awesome-icon icon="fa-solid fa-circle-exclamation" />
        {{ t('setup.proxyPage.hint') }}
      </div>
    </div>
    <div v-if="testResult" class="item2">
      <div class="result" :class="testResult.ok ? 'ok' : 'failed'">
        {{
          testResult.ok
            ? t('setup.proxyPage.testSuccess', { ms: testResult.millis, status: testResult.status })
            : t('setup.proxyPage.testFailure', { error: testResult.error })
        }}
      </div>
    </div>
    <div v-if="isMobile" class="item2">
      <div class="tips">
        <font-awesome-icon icon="fa-solid fa-circle-info" />
        {{ t('setup.proxyPage.mobileSystemHint') }}
      </div>
      <div class="tips">
        <font-awesome-icon icon="fa-solid fa-circle-exclamation" />
        {{ t('setup.proxyPage.mobileUnsupported') }}
      </div>
    </div>
    <div v-if="isLinux" class="item2">
      <div class="tips">
        <font-awesome-icon icon="fa-solid fa-circle-info" />
        {{ t('setup.proxyPage.linuxSystemHint') }}
      </div>
    </div>
    <div class="actions">
      <button
        type="button"
        class="btn btn-outline"
        :disabled="loading || testing"
        @click="testConnection"
      >
        {{ testing ? t('setup.proxyPage.testing') : t('setup.proxyPage.test') }}
      </button>
      <button
        type="button"
        class="btn btn-primary"
        :disabled="loading || saving || !dirty"
        @click="save"
      >
        {{ saving ? t('setup.proxyPage.saving') : t('setup.proxyPage.save') }}
      </button>
    </div>
    <div v-if="!isMobile" class="item2">
      <div class="tips">
        <font-awesome-icon icon="fa-solid fa-circle-info" />
        {{ t('setup.proxyPage.restartHint') }}
      </div>
      <button type="button" class="btn btn-text restart" @click="restartApp">
        {{ t('setup.proxyPage.restart') }}
      </button>
    </div>
  </div>
</template>

<style lang="scss" scoped>
#setupProxyView {
  overflow-y: auto;
  padding: calc(60px + env(safe-area-inset-top, 0)) 0 env(safe-area-inset-bottom, 0) 0;
  background-color: var(--color-bg-page);

  &::-webkit-scrollbar-track {
    margin: calc(60px + env(safe-area-inset-top, 0)) 0 env(safe-area-inset-bottom, 0) 0;
  }
}

.topBar {
  backdrop-filter: blur(10px);
  position: fixed;
  top: 0;
  width: 100%;
  z-index: 400;
  padding-top: env(safe-area-inset-top, 0);
  height: calc(env(safe-area-inset-top, 0) + 60px);
  background-color: var(--color-primary-90);
  color: var(--color-text-on-primary);
  display: flex;
  align-items: center;
  user-select: none;

  .goback {
    padding: 0 16px;
    height: 100%;
    display: flex;
    align-items: center;
    cursor: pointer;

    svg {
      font-size: 1.5rem;
      color: white;
    }

    &:active {
      opacity: 0.7;
    }
  }

  .label {
    font-size: 1.2rem;
    font-weight: 500;
  }
}

.item2 {
  color: var(--color-text-primary);
  font-size: 1rem;
  user-select: none;
  display: flex;
  width: 100%;
  overflow: hidden;
  padding: 16px 14px;
  flex-direction: column;
  align-items: flex-start;
  height: auto;

  .input {
    width: 100%;
    margin-top: 8px;
  }
}

.modeGroup {
  width: 100%;
  margin-top: 4px;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.modeOption {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  padding: 10px 4px;
  background: transparent;
  border: 0;
  border-radius: 4px;
  cursor: pointer;
  color: var(--color-text-secondary);
  font-family: inherit;
  font-size: 0.95rem;
  text-align: left;
  transition: color 0.15s;

  .dot {
    position: relative;
    flex-shrink: 0;
    width: 18px;
    height: 18px;
    border: 2px solid var(--color-text-secondary);
    border-radius: 50%;
    transition: border-color 0.15s;
  }

  &.active {
    color: var(--color-text-primary);
    font-weight: 500;

    .dot {
      border-color: var(--color-text-primary);

      &::after {
        content: '';
        position: absolute;
        inset: 3px;
        border-radius: 50%;
        background: var(--color-text-primary);
      }
    }
  }

  &:not(:disabled):hover .dot {
    border-color: var(--color-text-primary);
  }

  &:focus-visible {
    outline: 2px solid var(--color-text-primary);
    outline-offset: 2px;
  }

  &:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
}

.tips {
  display: flex;
  align-items: center;
  color: var(--color-text-hint);
  font-size: 0.8rem;
  margin-top: 8px;

  svg {
    margin-right: 4px;
    font-size: 0.8rem;
  }
}

.result {
  font-size: 0.85rem;
  margin-top: 8px;
  word-break: break-all;

  &.ok {
    color: var(--color-text-primary);
  }

  &.failed {
    color: var(--color-error-text);
  }
}

.actions {
  display: flex;
  gap: 8px;
  padding: 8px 14px 16px;
}

.btn {
  min-height: 36px;
  padding: 0 16px;
  border: 1px solid transparent;
  border-radius: 4px;
  font-family: inherit;
  font-size: 0.9rem;
  cursor: pointer;
  transition: opacity 0.15s, background-color 0.15s;

  &:focus-visible {
    outline: 2px solid var(--color-text-primary);
    outline-offset: 2px;
  }

  &:disabled {
    cursor: not-allowed;
  }
}

.btn-primary {
  background: var(--color-primary);
  color: var(--color-text-on-primary);

  // 禁用态换成中性底，避免半透明主色分不清状态
  &:disabled {
    background: var(--color-bg-section);
    border-color: var(--color-border);
    color: var(--color-text-placeholder);
  }
}

.btn-outline {
  background: transparent;
  border-color: var(--color-border);
  color: var(--color-text-primary);

  &:disabled {
    opacity: 0.4;
  }
}

.btn-text {
  background: transparent;
  border: 0;
  padding: 0 4px;
  min-height: 32px;
  color: var(--color-text-secondary);

  &:hover {
    color: var(--color-text-primary);
  }
}

.restart {
  margin-top: 8px;
}

.label {
  flex: 1;
  display: flex;
  align-items: center;
  justify-self: start;
  overflow: hidden;
}
</style>
