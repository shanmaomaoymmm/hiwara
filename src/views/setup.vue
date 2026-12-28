<script setup lang="ts">
import { computed, onActivated, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { invoke } from '@tauri-apps/api/core'
import { useAutoStatusBar } from '../composables/useAutoStatusBar'
import { setupStore } from '../core/store'
import { storeToRefs } from 'pinia'
import { logout } from '../core/auth'

defineOptions({
  name: 'Setup'
})

// 自动状态栏文字颜色自适应（根据 --color-primary-90 亮度判断）
useAutoStatusBar({ cssVar: '--color-primary-90' })

const { t } = useI18n()
const router = useRouter()
const setup = setupStore()
const { autoPlay, definition, searchMode, aria2Switch, language, imageConcurrencyMin, imageConcurrencyMax, preloadScreens } = storeToRefs(setup)

// 退出登录确认弹窗
const showLogoutDialog = ref(false)

// 代理模式由 Rust 侧持有，每次回到设置页重新读取，避免 keep-alive 缓存旧值
type ProxyMode = 'system' | 'manual' | 'direct'
const proxyMode = ref<ProxyMode>('system')
const proxyModeLabel = computed(() => {
  const keys: Record<ProxyMode, string> = {
    system: 'setup.proxyPage.modeSystem',
    manual: 'setup.proxyPage.modeManual',
    direct: 'setup.proxyPage.modeDirect'
  }
  return t(keys[proxyMode.value])
})
async function refreshProxyState() {
  try {
    const settings = await invoke<{ mode: ProxyMode; url: string }>('get_proxy_settings')
    proxyMode.value = settings.mode
  } catch (error) {
    console.error('读取代理设置失败:', error)
  }
}
onMounted(refreshProxyState)
onActivated(refreshProxyState)

// 返回上一页
const goBack = () => {
  router.back();
}
// 路由跳转
function routerGoTo(path: string) {
  router.push(path);
}

// 切换自动播放
const toggleAutoPlay = async (value: boolean | null) => {
  await setup.updateSetting('autoPlay', Boolean(value));
};

// 退出登录
const handleLogout = () => {
  showLogoutDialog.value = true
};

// 确认退出登录
const confirmLogout = async () => {
  showLogoutDialog.value = false
  try {
    await logout();
  } catch (error) {
    console.error('退出登录失败:', error);
  }
};

// 获取语言显示文本
const getLanguageLabel = (lang: string) => {
  const langMap: Record<string, string> = {
    auto: t('setup.languagePage.followSystem'),
    'zh-Hans': t('setup.languagePage.simplifiedChinese'),
    'zh-Hant': t('setup.languagePage.traditionalChinese'),
    en: t('setup.languagePage.english'),
    ja: t('setup.languagePage.japanese'),
    ko: t('setup.languagePage.korean'),
    fr: t('setup.languagePage.french'),
    es: t('setup.languagePage.spanish'),
    pt: t('setup.languagePage.portuguese'),
    de: t('setup.languagePage.german'),
    it: t('setup.languagePage.italian'),
    ru: t('setup.languagePage.russian'),
    uk: t('setup.languagePage.ukrainian'),
    th: t('setup.languagePage.thai'),
    vi: t('setup.languagePage.vietnamese'),
    km: t('setup.languagePage.khmer'),
    hi: t('setup.languagePage.hindi'),
    ar: t('setup.languagePage.arabic'),
    he: t('setup.languagePage.hebrew'),
    bo: t('setup.languagePage.tibetan'),
    ug: t('setup.languagePage.uyghur'),
    kk: t('setup.languagePage.kazakh'),
    'kk-Cyrl': t('setup.languagePage.kazakh'),
    'kk-Arab': t('setup.languagePage.kazakh'),
    'mn-Cyrl': t('setup.languagePage.mongolian'),
    'mn-Mong': t('setup.languagePage.mongolian')
  }
  return langMap[lang] || t('setup.languagePage.english')
}
</script>

<template>
  <div id="setupView">
    <div class="topBar">
      <div class="goback" @click="goBack">
        <font-awesome-icon icon="fa-solid fa-angle-left" />
      </div>
      <div class="label">
        {{ t('setup.title') }}
      </div>
    </div>
    <!-- 内容区域 -->
    <div class="item" style="border-top: solid 1px var(--color-border-setting);">
      <div class="label">{{ t('setup.autoPlay') }}</div>
      <div class="value">
        <v-switch
          v-model="autoPlay"
          @update:model-value="toggleAutoPlay"
          density="compact"
          color="#00796B"
        ></v-switch>
      </div>
    </div>
    <div class="item" @click="routerGoTo('/setup/definition')">
      <div class="label">{{ t('setup.defaultDefinition') }}</div>
      <div class="value">
        <span>{{
          definition === '360' ? '360P' :
          definition === '540' ? '540P' :
          t('setup.original')
        }}</span>
        <font-awesome-icon icon="fa-solid fa-angle-right" />
      </div>
    </div>
    <div class="item" @click="routerGoTo('/setup/searchMode')">
      <div class="label">{{ t('setup.defaultSearchMode') }}</div>
      <div class="value">
        <span>{{ searchMode === 0 ? t('setup.keywordSearch') : t('setup.tagSearch') }}</span>
        <font-awesome-icon icon="fa-solid fa-angle-right" />
      </div>
    </div>
    <div class="item" @click="routerGoTo('/setup/download')">
      <div class="label">{{ t('setup.downloadSettings') }}</div>
      <div class="value">
        <font-awesome-icon icon="fa-solid fa-angle-right" />
      </div>
    </div>
    <div class="item" @click="routerGoTo('/setup/imageLoad')">
      <div class="label">{{ t('setup.imageLoadSettings') }}</div>
      <div class="value">
        <span>{{ preloadScreens > 0 ? t('setup.preloadScreensShort', { n: preloadScreens }) : t('setup.disabled') }} · {{ imageConcurrencyMin }}~{{ imageConcurrencyMax }}</span>
        <font-awesome-icon icon="fa-solid fa-angle-right" />
      </div>
    </div>
    <div class="item" @click="routerGoTo('/setup/aria2')">
      <div class="label">{{ t('setup.aria2Settings') }}</div>
      <div class="value">
        <span>{{ aria2Switch ? t('setup.enabled') : t('setup.disabled') }}</span>
        <font-awesome-icon icon="fa-solid fa-angle-right" />
      </div>
    </div>
    <div class="item" @click="routerGoTo('/setup/proxy')">
      <div class="label">{{ t('setup.proxySettings') }}</div>
      <div class="value">
        <span>{{ proxyModeLabel }}</span>
        <font-awesome-icon icon="fa-solid fa-angle-right" />
      </div>
    </div>
    <div class="item" @click="routerGoTo('/setup/language')">
      <div class="label">{{ t('setup.language') }}</div>
      <div class="value">
        <span>{{ getLanguageLabel(language) }}</span>
        <font-awesome-icon icon="fa-solid fa-angle-right" />
      </div>
    </div>
    <!-- <div class="item">
      <div class="label">清理缓存</div>
      <div class="value">
        <font-awesome-icon icon="fa-solid fa-angle-right" />
      </div>
    </div> -->
    <div class="item" @click="routerGoTo('/setup/about')">
      <div class="label">{{ t('setup.about') }}</div>
      <div class="value">
        <font-awesome-icon icon="fa-solid fa-angle-right" />
      </div>
    </div>
    <div class="item" @click="handleLogout">
      <div class="label">{{ t('setup.logout') }}</div>
      <div class="value">
        <font-awesome-icon icon="fa-solid fa-angle-right" />
      </div>
    </div>

    <!-- 退出登录确认弹窗 -->
    <v-dialog v-model="showLogoutDialog" max-width="320" scrim="transparent">
      <v-card>
        <v-card-title>
          {{ t('setup.logoutDialog.title') }}
        </v-card-title>
        <v-card-text>
          {{ t('setup.logoutDialog.message') }}
        </v-card-text>
        <v-divider></v-divider>
        <v-card-actions class="justify-end">
          <v-btn variant="text" @click="showLogoutDialog = false">
            {{ t('setup.logoutDialog.cancel') }}
          </v-btn>
          <v-btn variant="text" color="#00796B" @click="confirmLogout">
            {{ t('setup.logoutDialog.confirm') }}
          </v-btn>
        </v-card-actions>
      </v-card>
    </v-dialog>
  </div>
</template>

<style lang="scss" scoped>
#setupView {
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

.item {
  border-bottom: solid 1px var(--color-border-setting);
  color: var(--color-text-primary);
  font-size: 1rem;
  cursor: pointer;
  user-select: none;
  display: flex;
  width: 100%;
  overflow: hidden;
  padding: 0 14px;
  height: 52px;

  .label {
    flex: 1;
    display: flex;
    align-items: center;
    justify-self: start;
    overflow: hidden;
  }

  .value {
    color: var(--color-text-hint);
    display: flex;
    align-items: center;
    justify-self: start;
  }

  .v-switch {
    transform: translateY(10px);
  }
}
</style>
