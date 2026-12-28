<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { tagFilter } from '../core/tagFilter';
import { filterPresetStore } from '../core/filterPresets';
import { officialTagsStore } from '../core/officialTags';
import type { FilterPreset } from '../core/database';
import { ai } from '../core/store';
import { showShortToast } from '../core/toast';

const { t } = useI18n();
const filter = tagFilter();
const presetStore = filterPresetStore();
const officialTagStore = officialTagsStore();
const aiStore = ai();

interface Props {
  modelValue?: string | undefined; // 当前筛选的时间参数
  showDate?: boolean; // 搜索页没有日期筛选
}

const props = withDefaults(defineProps<Props>(), {
  modelValue: undefined,
  showDate: true
});

const emit = defineEmits<{
  (e: 'update:modelValue', value: string | undefined): void;
  (e: 'confirm', value: string | undefined): void;
}>();

const drawerVisible = ref(false);

// 日期选择器状态
const selectedYear = ref<string | number>('all'); // 'all' 表示全部年份
const selectedMonth = ref<number>(0); // 0 表示全年

// 标签草稿，点「应用」才写回 store
const includeTags = ref<string[]>([]);
const excludeTags = ref<string[]>([]);
const tagInput = ref('');
const suggestionsMenuOpen = ref(false);
const tagInputAnchor = ref<HTMLElement | null>(null);
const helpDialogVisible = ref(false);
let suggestionTimer: ReturnType<typeof setTimeout> | null = null;

const presetName = ref('');
const presetNameError = ref<string | null>(null);
const presetDialogVisible = ref(false);
const presetDialogMode = ref<'save' | 'rename'>('save');
const editingPresetId = ref<number | null>(null);
const presetBusy = ref(false);
const deleteDialogVisible = ref(false);
const pendingDeletePreset = ref<FilterPreset | null>(null);
const overwriteDialogVisible = ref(false);
const overwritePresetName = ref('');


// 生成年份列表（全部年份 + 2014-今年）
const yearList = computed<{ title: string; value: string | number }[]>(() => {
  const currentYear = new Date().getFullYear();
  const years: { title: string; value: string | number }[] = [
    { title: t('home.dateFilter.allYears'), value: 'all' }
  ];
  for (let year = currentYear; year >= 2014; year--) {
    years.push({ title: String(year), value: year });
  }
  return years;
});

// 月份列表
const monthList = computed<{ title: string; value: number }[]>(() => {
  const months: { title: string; value: number }[] = [
    { title: t('home.dateFilter.fullYear'), value: 0 }
  ];
  for (let i = 1; i <= 12; i++) {
    months.push({ title: t(`home.dateFilter.months.${i}`), value: i });
  }
  return months;
});

const isMonthDisabled = computed(() => selectedYear.value === 'all');

const tagInputNormalized = computed(() =>
  tagInput.value.trim().toLowerCase().replace(/\s+/g, '_')
);

function clearSuggestionTimer() {
  if (suggestionTimer !== null) {
    clearTimeout(suggestionTimer);
    suggestionTimer = null;
  }
}

function onTagInputChange(value: string | null | number) {
  clearSuggestionTimer();
  const query = String(value ?? '').trim().toLowerCase().replace(/\s+/g, '_');
  if (!query) {
    officialTagStore.clearSearch();
    suggestionsMenuOpen.value = false;
    return;
  }
  suggestionsMenuOpen.value = true;
  suggestionTimer = setTimeout(() => {
    suggestionTimer = null;
    void officialTagStore.search(query, aiStore.value);
  }, 180);
}

function onTagInputFocus() {
  if (!tagInputNormalized.value) return;
  clearSuggestionTimer();
  suggestionsMenuOpen.value = true;
  void officialTagStore.search(tagInputNormalized.value, aiStore.value);
}

function retryOfficialSearch() {
  if (!tagInputNormalized.value) return;
  clearSuggestionTimer();
  suggestionsMenuOpen.value = true;
  void officialTagStore.search(tagInputNormalized.value, aiStore.value);
}

function pickTagSuggestion(tagId: string) {
  clearSuggestionTimer();
  suggestionsMenuOpen.value = false;
  tagInput.value = tagId;
  officialTagStore.clearSearch();
}

watch(drawerVisible, (isOpen) => {
  if (!isOpen) {
    clearSuggestionTimer();
    officialTagStore.clearSearch();
    suggestionsMenuOpen.value = false;
  }
});

// 拦截 Android 返回键：按层级依次关闭子弹窗、建议菜单、抽屉本身
function handleBackPressed(event: Event) {
  if (overwriteDialogVisible.value) {
    event.preventDefault();
    cancelOverwritePreset();
    return;
  }
  if (deleteDialogVisible.value) {
    event.preventDefault();
    deleteDialogVisible.value = false;
    pendingDeletePreset.value = null;
    return;
  }
  if (presetDialogVisible.value) {
    event.preventDefault();
    presetDialogVisible.value = false;
    return;
  }
  if (helpDialogVisible.value) {
    event.preventDefault();
    helpDialogVisible.value = false;
    return;
  }
  if (suggestionsMenuOpen.value) {
    event.preventDefault();
    suggestionsMenuOpen.value = false;
    return;
  }
  if (drawerVisible.value) {
    event.preventDefault();
    drawerVisible.value = false;
  }
}

onMounted(() => {
  window.addEventListener('filter-drawer-back-pressed', handleBackPressed);
});

onBeforeUnmount(() => {
  clearSuggestionTimer();
  window.removeEventListener('filter-drawer-back-pressed', handleBackPressed);
});

function setDateSelection(date?: string | null) {
  if (!date) {
    selectedYear.value = 'all';
    selectedMonth.value = 0;
    return;
  }
  const parts = date.split('-');
  const year = parseInt(parts[0], 10);
  const month = parts.length > 1 ? parseInt(parts[1], 10) : 0;
  selectedYear.value = Number.isNaN(year) ? 'all' : year;
  selectedMonth.value = Number.isNaN(month) ? 0 : month;
}

// 打开抽屉时恢复当前筛选状态
function openDrawer() {
  setDateSelection(props.showDate ? props.modelValue : null);
  includeTags.value = [...filter.include];
  excludeTags.value = [...filter.exclude];
  clearSuggestionTimer();
  tagInput.value = '';
  officialTagStore.clearSearch();
  suggestionsMenuOpen.value = false;
  helpDialogVisible.value = false;
  presetDialogVisible.value = false;
  overwriteDialogVisible.value = false;
  deleteDialogVisible.value = false;
  pendingDeletePreset.value = null;
  presetBusy.value = false;
  drawerVisible.value = true;
  void loadPresets();
}

// 生成时间参数字符串
function generateDateParam(): string | undefined {
  if (!props.showDate) return undefined;
  if (selectedYear.value === 'all') return undefined;
  if (selectedMonth.value === 0) return String(selectedYear.value);
  return `${selectedYear.value}-${selectedMonth.value}`;
}

function addTag(target: 'include' | 'exclude') {
  const tag = tagInputNormalized.value;
  const list = target === 'include' ? includeTags : excludeTags;
  const otherList = target === 'include' ? excludeTags : includeTags;
  if (tag) {
    if (!list.value.includes(tag)) list.value = [...list.value, tag];
    // 同一标签不能同时包含与排除，加入一侧时自动从另一侧移除
    if (otherList.value.includes(tag)) otherList.value = otherList.value.filter((item) => item !== tag);
  }
  clearSuggestionTimer();
  tagInput.value = '';
  officialTagStore.clearSearch();
  suggestionsMenuOpen.value = false;
}

function removeTag(target: 'include' | 'exclude', tag: string) {
  const list = target === 'include' ? includeTags : excludeTags;
  list.value = list.value.filter((item) => item !== tag);
}

// 确认选择：标签与日期一起生效
function confirmSelection() {
  filter.setInclude(includeTags.value);
  filter.setExclude(excludeTags.value);
  const dateParam = generateDateParam();
  emit('update:modelValue', dateParam);
  emit('confirm', dateParam);
  drawerVisible.value = false;
}

// 重置选择：清空日期与标签
function resetSelection() {
  selectedYear.value = 'all';
  selectedMonth.value = 0;
  includeTags.value = [];
  excludeTags.value = [];
  clearSuggestionTimer();
  tagInput.value = '';
  officialTagStore.clearSearch();
  suggestionsMenuOpen.value = false;
}

async function loadPresets() {
  try {
    await presetStore.load(true);
  } catch (error) {
    console.error('Failed to load filter presets:', error);
    showShortToast(t('filter.presetLoadFailed'));
  }
}

function presetTagsText(preset: FilterPreset): string {
  return [
    ...preset.include.map((tag) => `+${tag}`),
    ...preset.exclude.map((tag) => `-${tag}`),
  ].join('  ');
}

function applyPreset(preset: FilterPreset) {
  includeTags.value = [...preset.include];
  excludeTags.value = [...preset.exclude];
  clearSuggestionTimer();
  tagInput.value = '';
  officialTagStore.clearSearch();
  suggestionsMenuOpen.value = false;
  if (props.showDate) setDateSelection(preset.date);
  confirmSelection();
}

function openSavePresetDialog() {
  if (includeTags.value.length === 0 && excludeTags.value.length === 0) {
    showShortToast(t('filter.presetNeedTags'));
    return;
  }
  presetDialogMode.value = 'save';
  editingPresetId.value = null;
  presetName.value = '';
  presetNameError.value = null;
  presetDialogVisible.value = true;
}

function openRenamePresetDialog(preset: FilterPreset) {
  presetDialogMode.value = 'rename';
  editingPresetId.value = preset.id;
  presetName.value = preset.name;
  presetNameError.value = null;
  presetDialogVisible.value = true;
}

async function submitPresetDialog() {
  if (presetBusy.value) return;
  const name = presetName.value.trim();
  if (!name) {
    presetNameError.value = t('filter.presetNameRequired');
    return;
  }
  if (name.length > 40) {
    presetNameError.value = t('filter.presetNameTooLong');
    return;
  }
  presetNameError.value = null;
  presetBusy.value = true;
  try {
    if (presetDialogMode.value === 'save') {
      await presetStore.save(
        name,
        includeTags.value,
        excludeTags.value,
        props.showDate ? generateDateParam() ?? null : null,
        false
      );
      showShortToast(t('filter.presetSaved'));
    } else if (editingPresetId.value !== null) {
      await presetStore.rename(editingPresetId.value, name);
      showShortToast(t('filter.presetRenamed'));
    }
    presetDialogVisible.value = false;
  } catch (error) {
    const code = error instanceof Error ? error.message : '';
    if (code === 'PRESET_NAME_EXISTS' && presetDialogMode.value === 'save') {
      overwritePresetName.value = name;
      presetDialogVisible.value = false;
      overwriteDialogVisible.value = true;
    } else if (code === 'PRESET_NAME_EXISTS') presetNameError.value = t('filter.presetNameExists');
    else if (code === 'PRESET_NAME_REQUIRED') presetNameError.value = t('filter.presetNameRequired');
    else if (code === 'PRESET_NAME_TOO_LONG') presetNameError.value = t('filter.presetNameTooLong');
    else if (code === 'PRESET_EMPTY') {
      presetDialogVisible.value = false;
      showShortToast(t('filter.presetNeedTags'));
    } else {
      console.error('Failed to save filter preset:', error);
      showShortToast(t('filter.presetSaveFailed'));
    }
  } finally {
    presetBusy.value = false;
  }
}

async function confirmOverwritePreset() {
  if (presetBusy.value) return;
  presetBusy.value = true;
  try {
    // 搜索页不显示日期筛选，覆盖同名方案时保留其原有日期
    const preservedDate = props.showDate
      ? (generateDateParam() ?? null)
      : (presetStore.presets.find(
          (preset) => preset.name.toLowerCase() === overwritePresetName.value.toLowerCase()
        )?.date ?? null);
    await presetStore.save(
      overwritePresetName.value,
      includeTags.value,
      excludeTags.value,
      preservedDate,
      true
    );
    overwriteDialogVisible.value = false;
    showShortToast(t('filter.presetOverwritten'));
  } catch (error) {
    console.error('Failed to overwrite filter preset:', error);
    showShortToast(t('filter.presetSaveFailed'));
  } finally {
    presetBusy.value = false;
  }
}

function cancelOverwritePreset() {
  overwriteDialogVisible.value = false;
  presetName.value = overwritePresetName.value;
  presetNameError.value = null;
  presetDialogVisible.value = true;
}

function askDeletePreset(preset: FilterPreset) {
  pendingDeletePreset.value = preset;
  deleteDialogVisible.value = true;
}

async function confirmDeletePreset() {
  const preset = pendingDeletePreset.value;
  if (!preset || presetBusy.value) return;
  presetBusy.value = true;
  try {
    await presetStore.remove(preset.id);
    deleteDialogVisible.value = false;
    pendingDeletePreset.value = null;
    showShortToast(t('filter.presetDeleted'));
  } catch (error) {
    console.error('Failed to delete filter preset:', error);
    showShortToast(t('filter.presetDeleteFailed'));
  } finally {
    presetBusy.value = false;
  }
}

// 暴露方法给父组件
defineExpose({
  openDrawer
});
</script>

<template>
  <v-bottom-sheet v-model="drawerVisible" inset>
    <v-sheet class="sheet">
      <div class="sheet-body">
        <div class="drawer-header">
          <h3 class="drawer-title">{{ t('filter.title') }}</h3>
          <div class="header-actions">
            <v-btn variant="text" size="small" @click="resetSelection">
              <font-awesome-icon icon="fa-solid fa-rotate-left" class="mr-1" />
              {{ t('filter.clear') }}
            </v-btn>
            <v-btn variant="text" size="small" @click="helpDialogVisible = true">
              <font-awesome-icon icon="fa-solid fa-circle-info" class="mr-1" />
              {{ t('filter.help') }}
            </v-btn>
            <v-btn icon variant="text" size="small" :aria-label="t('filter.close')" @click="drawerVisible = false">
              <font-awesome-icon icon="fa-solid fa-xmark" />
            </v-btn>
          </div>
        </div>

        <v-divider class="mb-3"></v-divider>

        <div class="preset-section">
          <div class="preset-header">
            <label class="selector-label">{{ t('filter.presetTitle') }}</label>
            <v-btn variant="text" size="small" density="compact" color="#00796B" @click="openSavePresetDialog">
              {{ t('filter.savePreset') }}
            </v-btn>
          </div>
          <div v-if="presetStore.presets.length === 0" class="preset-empty">
            {{ t('filter.presetEmpty') }}
          </div>
          <div v-else class="preset-list">
            <div
              v-for="preset in presetStore.presets"
              :key="preset.id"
              class="preset-row"
              role="button"
              tabindex="0"
              @click="applyPreset(preset)"
              @keydown.enter.prevent="applyPreset(preset)"
            >
              <div class="preset-info">
                <div class="preset-top">
                  <span class="preset-name">{{ preset.name }}</span>
                  <span v-if="preset.date" class="preset-date">{{ preset.date }}</span>
                </div>
                <div class="preset-tags">{{ presetTagsText(preset) }}</div>
              </div>
              <v-btn
                icon
                variant="text"
                size="x-small"
                class="preset-action-btn"
                :aria-label="t('filter.renamePreset')"
                @click.stop="openRenamePresetDialog(preset)"
              >
                <font-awesome-icon icon="fa-solid fa-pen" />
              </v-btn>
              <v-btn
                icon
                variant="text"
                size="x-small"
                class="preset-action-btn"
                :aria-label="t('filter.deletePreset')"
                @click.stop="askDeletePreset(preset)"
              >
                <font-awesome-icon icon="fa-solid fa-trash" />
              </v-btn>
            </div>
          </div>
        </div>

        <div v-if="showDate" class="selector-container">
          <div class="selector-item">
            <label class="selector-label">{{ t('home.dateFilter.year') }}</label>
            <v-select
              v-model="selectedYear"
              :items="yearList"
              item-title="title"
              item-value="value"
              variant="outlined"
              density="comfortable"
              hide-details
              class="select"
            ></v-select>
          </div>
          <div class="selector-item">
            <label class="selector-label">{{ t('home.dateFilter.monthLabel') }}</label>
            <v-select
              v-model="selectedMonth"
              :items="monthList"
              :disabled="isMonthDisabled"
              item-title="title"
              item-value="value"
              variant="outlined"
              density="comfortable"
              hide-details
              class="select"
            ></v-select>
          </div>
        </div>

        <div class="tag-section">
          <label class="selector-label">{{ t('filter.tagInputLabel') }}</label>
          <div class="tag-input">
            <div ref="tagInputAnchor" class="tag-input-anchor">
              <v-text-field
                v-model="tagInput"
                :placeholder="t('filter.tagPlaceholder')"
                variant="outlined"
                density="comfortable"
                hide-details
                class="input"
                autocomplete="off"
                @focus="onTagInputFocus"
                @update:model-value="onTagInputChange"
              ></v-text-field>
            </div>
            <v-btn variant="tonal" color="#00796B" size="small" @click="addTag('include')">
              {{ t('filter.addToInclude') }}
            </v-btn>
            <v-btn variant="tonal" color="error" size="small" @click="addTag('exclude')">
              {{ t('filter.addToExclude') }}
            </v-btn>
          </div>
          <v-menu
            v-model="suggestionsMenuOpen"
            :activator="tagInputAnchor"
            location="top"
            :offset="8"
            :open-on-click="false"
            :close-on-content-click="false"
          >
            <v-card class="suggestions-popover">
              <div v-if="officialTagStore.error" class="suggestion-status suggestion-error">
                {{ t('filter.officialSuggestionsFailed') }}
                <v-btn variant="text" size="small" color="#00796B" @click="retryOfficialSearch">
                  {{ t('filter.retry') }}
                </v-btn>
              </div>
              <div v-else-if="officialTagStore.results.length === 0 && officialTagStore.searching" class="suggestion-status">
                {{ t('filter.officialSuggestionsLoading') }}
              </div>
              <div v-else-if="officialTagStore.results.length === 0" class="suggestion-status">
                {{ t('filter.officialSuggestionsNone') }}
              </div>
              <div v-else class="official-tag-list">
                <v-chip
                  v-for="tag in officialTagStore.results"
                  :key="tag.id"
                  variant="tonal"
                  size="small"
                  class="official-tag-chip"
                  :title="tag.type"
                  @click="pickTagSuggestion(tag.id)"
                >
                  {{ tag.id }}
                </v-chip>
              </div>
              <div v-if="officialTagStore.searching && officialTagStore.results.length > 0" class="suggestion-status">
                {{ t('filter.officialSuggestionsLoading') }}
              </div>
            </v-card>
          </v-menu>
        </div>

        <div class="tag-section">
          <label class="selector-label">{{ t('filter.includeTags') }}</label>
          <div v-if="includeTags.length" class="chips">
            <v-chip
              v-for="tag in includeTags"
              :key="tag"
              class="tag-chip"
            >
              <span class="chip-text">{{ tag }}</span>
              <button
                type="button"
                class="chip-remove"
                :aria-label="t('filter.removeTag')"
                @click.stop="removeTag('include', tag)"
              >✕</button>
            </v-chip>
          </div>
        </div>

        <div class="tag-section">
          <label class="selector-label">{{ t('filter.excludeTags') }}</label>
          <div v-if="excludeTags.length" class="chips">
            <v-chip
              v-for="tag in excludeTags"
              :key="tag"
              class="tag-chip exclude"
            >
              <span class="chip-text">{{ tag }}</span>
              <button
                type="button"
                class="chip-remove"
                :aria-label="t('filter.removeTag')"
                @click.stop="removeTag('exclude', tag)"
              >✕</button>
            </v-chip>
          </div>
        </div>
      </div>

      <div class="button-group">
        <v-btn block color="#00796B" size="large" @click="confirmSelection">
          {{ t('filter.apply') }}
        </v-btn>
      </div>
    </v-sheet>
  </v-bottom-sheet>

  <v-dialog v-model="presetDialogVisible" max-width="420">
    <v-card>
      <v-card-title>
        {{ presetDialogMode === 'save' ? t('filter.savePresetTitle') : t('filter.renamePresetTitle') }}
      </v-card-title>
      <v-card-text>
        <v-text-field
          v-model="presetName"
          :label="t('filter.presetName')"
          :error-messages="presetNameError ? [presetNameError] : []"
          :hint="presetDialogMode === 'save' ? t('filter.presetOverwriteHint') : undefined"
          persistent-hint
          maxlength="40"
          variant="outlined"
          density="comfortable"
          autofocus
          @update:model-value="presetNameError = null"
          @keydown.enter.prevent="submitPresetDialog"
        ></v-text-field>
      </v-card-text>
      <v-card-actions>
        <v-spacer></v-spacer>
        <v-btn variant="text" style="color: var(--color-text-secondary)" :disabled="presetBusy" @click="presetDialogVisible = false">
          {{ t('filter.cancel') }}
        </v-btn>
        <v-btn color="#00796B" :loading="presetBusy" :disabled="presetBusy" @click="submitPresetDialog">
          {{ presetDialogMode === 'save' ? t('filter.save') : t('filter.rename') }}
        </v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>

  <v-dialog v-model="deleteDialogVisible" max-width="380">
    <v-card>
      <v-card-title>{{ t('filter.presetDeleteTitle') }}</v-card-title>
      <v-card-text>{{ t('filter.presetDeleteConfirm', { name: pendingDeletePreset?.name || '' }) }}</v-card-text>
      <v-card-actions>
        <v-spacer></v-spacer>
        <v-btn variant="text" style="color: var(--color-text-secondary)" :disabled="presetBusy" @click="deleteDialogVisible = false">
          {{ t('filter.cancel') }}
        </v-btn>
        <v-btn color="error" variant="tonal" :loading="presetBusy" :disabled="presetBusy" @click="confirmDeletePreset">
          {{ t('filter.delete') }}
        </v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>

  <v-dialog v-model="overwriteDialogVisible" max-width="380">
    <v-card>
      <v-card-title>{{ t('filter.overwriteTitle') }}</v-card-title>
      <v-card-text>{{ t('filter.overwriteConfirm', { name: overwritePresetName }) }}</v-card-text>
      <v-card-actions>
        <v-spacer></v-spacer>
        <v-btn variant="text" style="color: var(--color-text-secondary)" :disabled="presetBusy" @click="cancelOverwritePreset">
          {{ t('filter.cancel') }}
        </v-btn>
        <v-btn color="#00796B" :loading="presetBusy" :disabled="presetBusy" @click="confirmOverwritePreset">
          {{ t('filter.overwrite') }}
        </v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>

  <v-dialog v-model="helpDialogVisible" max-width="460">
    <v-card>
      <v-card-title>{{ t('filter.helpTitle') }}</v-card-title>
      <v-card-text>
        <div class="help-section">
          <div class="help-heading">{{ t('filter.helpTagsTitle') }}</div>
          <p>{{ t('filter.helpTagsBody') }}</p>
        </div>
        <div class="help-section">
          <div class="help-heading">{{ t('filter.helpIncludeTitle') }}</div>
          <p>{{ t('filter.helpIncludeBody') }}</p>
        </div>
        <div class="help-section">
          <div class="help-heading">{{ t('filter.helpExcludeTitle') }}</div>
          <p>{{ t('filter.helpExcludeBody') }}</p>
        </div>
        <div class="help-section">
          <div class="help-heading">{{ t('filter.helpPresetsTitle') }}</div>
          <p>{{ t('filter.helpPresetsBody') }}</p>
        </div>
      </v-card-text>
      <v-card-actions>
        <v-spacer></v-spacer>
        <v-btn color="#00796B" variant="tonal" @click="helpDialogVisible = false">
          {{ t('filter.helpClose') }}
        </v-btn>
      </v-card-actions>
    </v-card>
  </v-dialog>
</template>

<style lang="scss" scoped>
.sheet {
  // 移动端底部可能被系统导航条/手势条覆盖，横屏时左右也可能有导航条/刘海；
  // 部分 WebView 的 env() 为 0，用固定值兜底。
  padding:
    16px
    calc(16px + env(safe-area-inset-right, 0px))
    calc(16px + max(env(safe-area-inset-bottom, 0px), 48px))
    calc(16px + env(safe-area-inset-left, 0px));
}

.sheet-body {
  max-height: 58vh;
  overflow-y: auto;
  overflow-x: hidden;
}

.drawer-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-bottom: 8px;

  .drawer-title {
    margin: 0;
    font-size: 1.2rem;
    font-weight: 500;
    color: var(--color-text-secondary);
  }

  .header-actions {
    display: flex;
    align-items: center;
    gap: 2px;

    :deep(.v-btn) {
      color: var(--color-text-secondary) !important;
    }
  }
}

.selector-container {
  display: flex;
  gap: 16px;

  .selector-item {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
}

.selector-label {
  font-size: 0.9rem;
  color: var(--color-text-placeholder);
  font-weight: 500;
}

.preset-section {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-bottom: 12px;

  .preset-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .preset-empty {
    font-size: 0.8rem;
    color: var(--color-text-hint);
  }

  .preset-list {
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 148px;
    overflow-y: auto;
  }

  .preset-row {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 5px 4px 5px 10px;
    border: 1px solid var(--color-bg-tag-border);
    border-radius: 8px;
    background-color: var(--color-bg-section);
    cursor: pointer;

    &:active {
      background-color: var(--color-bg-section-alt);
    }

    .preset-info {
      flex: 1;
      min-width: 0;
    }

    .preset-top {
      display: flex;
      align-items: baseline;
      gap: 6px;
      min-width: 0;
    }

    .preset-name {
      font-size: 0.88rem;
      font-weight: 500;
      color: var(--color-text-primary);
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    .preset-date {
      flex: 0 0 auto;
      font-size: 0.72rem;
      color: var(--color-text-hint);
    }

    .preset-tags {
      margin-top: 1px;
      font-size: 0.74rem;
      color: var(--color-text-secondary);
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    :deep(.preset-action-btn) {
      color: var(--color-text-secondary) !important;
    }
  }
}

.select {
  :deep(.v-field) {
    background-color: var(--color-bg-section);
  }

  :deep(.v-label) {
    color: var(--color-text-placeholder) !important;
  }

  :deep(.v-select__selection) {
    color: var(--color-text-primary) !important;
  }

  :deep(.v-field__input) {
    color: var(--color-text-primary) !important;
  }
}

.tag-section {
  margin-top: 16px;
  display: flex;
  flex-direction: column;
  gap: 8px;

  .tag-input {
    display: flex;
    align-items: center;
    gap: 8px;

    .tag-input-anchor {
      flex: 1;
      min-width: 0;
    }

    .tag-input-anchor .input {
      width: 100%;
    }

    > .v-btn {
      flex: 0 0 auto;
    }
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .tag-chip {
    background-color: var(--color-bg-tag) !important;
    color: var(--color-text-primary) !important;
    border: 1px solid var(--color-bg-tag-border);
    opacity: 1;

    &.exclude {
      border-color: var(--color-error-text);
    }

    :deep(.v-chip__close) {
      color: var(--color-text-secondary) !important;
      opacity: 1;
    }

    :deep(.v-chip__close:hover) {
      color: var(--color-text-primary) !important;
    }

    .chip-text {
      margin-right: 2px;
    }

    // 自绘移除按钮：Vuetify 的 closable 图标太小且颜色不可控
    .chip-remove {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      width: 20px;
      height: 20px;
      margin-left: 6px;
      padding: 0;
      border: 0;
      border-radius: 50%;
      background: transparent;
      color: var(--color-text-primary);
      font-size: 14px;
      line-height: 1;
      cursor: pointer;

      &:hover {
        background: var(--color-bg-section-alt);
      }
    }
  }

}

.suggestions-popover {
  width: min(360px, calc(100vw - 32px));
  max-height: min(46vh, 320px);
  overflow-y: auto;
  padding: 8px;
  display: flex;
  flex-direction: column;
  gap: 4px;

  .official-tag-list {
    max-height: none;
    overflow: visible;
  }
}

.suggestion-status {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 0.8rem;
  color: var(--color-text-hint);
}

.suggestion-error {
  color: var(--color-error-text);
}

.official-tag-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  max-height: 32vh;
  overflow-y: auto;
  padding: 4px 0;
}

.official-tag-chip {
  cursor: pointer;
}

.help-section {
  & + & {
    margin-top: 12px;
  }

  p {
    margin: 4px 0 0;
    font-size: 0.9rem;
    line-height: 1.5;
    color: var(--color-text-secondary);
  }
}

.help-heading {
  font-size: 0.9rem;
  font-weight: 600;
  color: var(--color-text-primary);
}

.button-group {
  display: flex;
  flex-direction: column;
  margin-top: 12px;
}
</style>
