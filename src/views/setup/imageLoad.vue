<script setup lang="ts">
import { useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { storeToRefs } from 'pinia'
import { setupStore } from '../../core/store'
import {
  DEFAULT_IMAGE_CONCURRENCY_MIN,
  DEFAULT_IMAGE_CONCURRENCY_MAX,
} from '../../core/api/imageScheduler'
import {
  DEFAULT_PRELOAD_SCREENS,
  MAX_PRELOAD_SCREENS,
} from '../../composables/usePagePrefetcher'

defineOptions({
  name: 'SetupImageLoad'
})

const { t } = useI18n()
const router = useRouter()
const setup = setupStore()
const { imageConcurrencyMin, imageConcurrencyMax, preloadScreens } = storeToRefs(setup)

const goBack = () => {
  router.back()
}

const onPreloadScreensChange = async (value: number) => {
  const next = Math.min(MAX_PRELOAD_SCREENS, Math.max(0, Math.round(value)))
  await setup.updateSetting('preloadScreens', next)
}

const onMinChange = async (value: number) => {
  const nextMin = Math.min(24, Math.max(1, Math.round(value)))
  const nextMax = Math.max(nextMin, imageConcurrencyMax.value)
  await setup.updateSetup({
    imageConcurrencyMin: nextMin,
    imageConcurrencyMax: nextMax,
  })
}

const onMaxChange = async (value: number) => {
  const nextMax = Math.min(24, Math.max(1, Math.round(value)))
  const nextMin = Math.min(imageConcurrencyMin.value, nextMax)
  await setup.updateSetup({
    imageConcurrencyMin: nextMin,
    imageConcurrencyMax: nextMax,
  })
}

const resetDefault = async () => {
  await setup.updateSetup({
    preloadScreens: DEFAULT_PRELOAD_SCREENS,
    imageConcurrencyMin: DEFAULT_IMAGE_CONCURRENCY_MIN,
    imageConcurrencyMax: DEFAULT_IMAGE_CONCURRENCY_MAX,
  })
}
</script>

<template>
  <div id="setupImageLoadView">
    <div class="topBar">
      <div class="goback" @click="goBack">
        <font-awesome-icon icon="fa-solid fa-angle-left" />
      </div>
      <div class="label">
        {{ t('setup.imageLoadPage.title') }}
      </div>
    </div>

    <div class="item">
      <div class="label">{{ t('setup.imageLoadPage.preloadScreens') }}</div>
      <div class="slider-row">
        <v-slider
          :model-value="preloadScreens"
          :min="0"
          :max="MAX_PRELOAD_SCREENS"
          :step="1"
          thumb-label
          color="#00796B"
          hide-details
          class="slider"
          @update:model-value="onPreloadScreensChange"
        />
        <span class="slider-value">
          {{ preloadScreens > 0 ? t('setup.preloadScreensShort', { n: preloadScreens }) : t('setup.disabled') }}
        </span>
      </div>
    </div>

    <div class="item">
      <div class="label">{{ t('setup.imageLoadPage.minConcurrency') }}</div>
      <div class="slider-row">
        <v-slider
          :model-value="imageConcurrencyMin"
          :min="1"
          :max="24"
          :step="1"
          thumb-label
          color="#00796B"
          hide-details
          class="slider"
          @update:model-value="onMinChange"
        />
        <span class="slider-value">{{ imageConcurrencyMin }}</span>
      </div>
    </div>

    <div class="item">
      <div class="label">{{ t('setup.imageLoadPage.maxConcurrency') }}</div>
      <div class="slider-row">
        <v-slider
          :model-value="imageConcurrencyMax"
          :min="1"
          :max="24"
          :step="1"
          thumb-label
          color="#00796B"
          hide-details
          class="slider"
          @update:model-value="onMaxChange"
        />
        <span class="slider-value">{{ imageConcurrencyMax }}</span>
      </div>
    </div>

    <div class="hint-block">
      <p class="hint">{{ t('setup.imageLoadPage.preloadHint') }}</p>
      <p class="hint">{{ t('setup.imageLoadPage.hint') }}</p>
      <v-btn
        variant="outlined"
        size="small"
        color="#00796B"
        class="reset-btn"
        @click="resetDefault"
      >
        {{ t('setup.imageLoadPage.resetDefault') }}
      </v-btn>
    </div>
  </div>
</template>

<style lang="scss" scoped>
#setupImageLoadView {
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
  user-select: none;
  display: flex;
  flex-direction: column;
  width: 100%;
  overflow: hidden;
  padding: 14px;

  .label {
    margin-bottom: 8px;
  }

  .slider-row {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;

    .slider {
      flex: 1;
    }

    .slider-value {
      font-size: 1rem;
      font-weight: 500;
      min-width: 48px;
      text-align: right;
      white-space: nowrap;
    }
  }
}

.hint-block {
  padding: 14px;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 10px;

  .hint {
    margin: 0;
    font-size: 0.85rem;
    line-height: 1.5;
    color: var(--color-text-muted-light);
  }
}
</style>
