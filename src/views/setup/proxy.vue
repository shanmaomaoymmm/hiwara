<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { invoke } from '@tauri-apps/api/core'
import { showShortToast } from '../../core/toast'
import { useAutoStatusBar } from '../../composables/useAutoStatusBar'
import { setupStore, type ProxyMode, type ProxySettings } from '../../core/store'

defineOptions({
  name: 'SetupProxy'
})

// 与设置页一致：按 --color-primary-90 亮度自动适配状态栏文字颜色
useAutoStatusBar({ cssVar: '--color-primary-90' })

interface ProxyTestResult {
  ok: boolean
  millis: number
  status?: number
  error?: string
}

const { t } = useI18n()
const router = useRouter()
const setup = setupStore()

// 仅具备「跟随系统代理」功能的平台才展示该选项（桌面端为平台能力，与当前是否配置代理无关）
const systemAvailable = ref(false)
const modeOrder = computed<ProxyMode[]>(() =>
  systemAvailable.value
    ? ['system', 'direct', 'http', 'socks5']
    : ['direct', 'http', 'socks5']
)

const mode = ref<ProxyMode>('direct')
const address = ref('')
const username = ref('')
const password = ref('')
const savedMode = ref<ProxyMode>('direct')
const savedAddress = ref('')
const savedUsername = ref('')
const savedPassword = ref('')
const loading = ref(true)
const testing = ref(false)
const saving = ref(false)
const testResult = ref<ProxyTestResult | null>(null)

const needsAddress = computed(() => mode.value === 'http' || mode.value === 'socks5')
const dirty = computed(
  () =>
    mode.value !== savedMode.value ||
    address.value.trim() !== savedAddress.value ||
    username.value !== savedUsername.value ||
    password.value !== savedPassword.value
)
const modeLabel = (value: ProxyMode) => {
  if (value === 'system') return t('setup.proxyPage.modeSystem')
  if (value === 'http') return t('setup.proxyPage.modeHttp')
  if (value === 'socks5') return t('setup.proxyPage.modeSocks5')
  return t('setup.proxyPage.modeDirect')
}
const modeOptions = computed(() =>
  modeOrder.value.map((value) => ({ value, label: modeLabel(value) }))
)
const addressPlaceholder = computed(() =>
  mode.value === 'socks5' ? 'socks5://host:port' : 'http://host:port'
)

let navigating = false
const goBack = () => {
  if (navigating) return
  navigating = true
  router.back()
  // 过渡期间防连点，避免动画叠加；超时后自动解除，防止导航被拦截时卡死
  window.setTimeout(() => { navigating = false }, 400)
}

const applySettings = (settings: ProxySettings) => {
  const displayMode = modeOrder.value.includes(settings.mode) ? settings.mode : 'direct'
  mode.value = displayMode
  address.value = settings.url
  username.value = settings.username || ''
  password.value = settings.password || ''
  savedMode.value = displayMode
  savedAddress.value = settings.url
  savedUsername.value = settings.username || ''
  savedPassword.value = settings.password || ''
}

onMounted(async () => {
  try {
    const [settings, available] = await Promise.all([
      invoke<ProxySettings>('get_proxy_settings'),
      invoke<boolean>('system_proxy_available').catch(() => false)
    ])
    systemAvailable.value = available
    applySettings(settings)
  } catch (error) {
    console.error('读取代理设置失败:', error)
  } finally {
    loading.value = false
  }
})

async function selectMode(value: ProxyMode) {
  if (mode.value === value) return
  mode.value = value
  testResult.value = null
  // 无代理 / 跟随系统无需代理地址，也不需要测试连接：选择即保存生效
  if (needsAddress.value) return
  saving.value = true
  try {
    const saved = await invoke<ProxySettings>('set_proxy_settings', {
      mode: mode.value,
      url: address.value.trim(),
      username: username.value.trim(),
      password: password.value
    })
    applySettings(saved)
    await setup.saveProxySettings(saved)
  } catch (error) {
    showShortToast(String(error))
  } finally {
    saving.value = false
  }
}

async function testConnection() {
  const url = address.value.trim()
  if (needsAddress.value && !url) {
    showShortToast(t('setup.proxyPage.invalidAddress'))
    return
  }
  testing.value = true
  testResult.value = null
  try {
    testResult.value = await invoke<ProxyTestResult>('test_proxy', {
      mode: mode.value,
      url,
      username: username.value.trim(),
      password: password.value
    })
  } catch (error) {
    testResult.value = { ok: false, millis: 0, error: String(error) }
  } finally {
    testing.value = false
  }
}

async function save() {
  const url = address.value.trim()
  if (needsAddress.value && !url) {
    showShortToast(t('setup.proxyPage.invalidAddress'))
    return
  }
  saving.value = true
  try {
    const saved = await invoke<ProxySettings>('set_proxy_settings', {
      mode: mode.value,
      url,
      username: username.value.trim(),
      password: password.value
    })
    applySettings(saved)
    await setup.saveProxySettings(saved)
    testResult.value = null
  } catch (error) {
    showShortToast(String(error))
  } finally {
    saving.value = false
  }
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
    <div class="item2">
      <div class="sectionLabel">{{ t('setup.proxyPage.mode') }}</div>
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
          @click="selectMode(option.value)"
        >
          <span class="dot" aria-hidden="true"></span>
          <span class="modeText">{{ option.label }}</span>
        </button>
      </div>
    </div>
    <div v-if="needsAddress" class="item2 fields">
      <div class="field">
        <div class="sectionLabel">{{ t('setup.proxyPage.address') }}</div>
        <input
          v-model="address"
          class="fieldInput"
          type="text"
          :placeholder="addressPlaceholder"
          :disabled="loading"
          autocomplete="off"
          spellcheck="false"
          @keyup.enter="testConnection"
        />
      </div>
      <div class="field">
        <div class="sectionLabel">{{ t('setup.proxyPage.username') }}</div>
        <input
          v-model="username"
          class="fieldInput"
          type="text"
          :placeholder="t('setup.proxyPage.optional')"
          :disabled="loading"
          autocomplete="off"
          spellcheck="false"
        />
      </div>
      <div class="field">
        <div class="sectionLabel">{{ t('setup.proxyPage.password') }}</div>
        <input
          v-model="password"
          class="fieldInput"
          type="password"
          :placeholder="t('setup.proxyPage.optional')"
          :disabled="loading"
          autocomplete="new-password"
        />
      </div>
    </div>
    <div v-if="needsAddress && testResult" class="item2">
      <div class="result" :class="testResult.ok ? 'ok' : 'failed'">
        {{
          testResult.ok
            ? t('setup.proxyPage.testSuccess', { ms: testResult.millis, status: testResult.status })
            : t('setup.proxyPage.testFailure', { error: testResult.error })
        }}
      </div>
    </div>
    <div v-if="needsAddress" class="actions">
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
}

.sectionLabel {
  font-size: 0.95rem;
  color: var(--color-text-primary);
  margin-bottom: 8px;
}

.fields {
  gap: 14px;
  padding-top: 4px;
}

.field {
  width: 100%;
}

.fieldInput {
  width: 100%;
  min-height: 40px;
  padding: 0 12px;
  border: 1px solid var(--color-border);
  border-radius: 4px;
  background: var(--color-bg-section);
  color: var(--color-text-primary);
  font-family: inherit;
  font-size: 0.92rem;
  outline: none;
  transition: border-color 0.15s, background-color 0.15s;

  &::placeholder {
    color: var(--color-text-placeholder);
  }

  &:focus {
    border-color: var(--color-primary);
    background: var(--color-bg-page);
  }

  &:disabled {
    opacity: 0.5;
    cursor: not-allowed;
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

.result {
  font-size: 0.85rem;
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
</style>
