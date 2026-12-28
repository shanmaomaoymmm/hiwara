<script setup lang="ts">
import searchBar from '../../component/home/searchBar.vue';
import cardButton from '../../component/cardButton.vue';
import FilterDrawer from '../FilterDrawer.vue';
import FilterIcon from '../FilterIcon.vue';
import { tagFilter, matchesTagFilter, tagIds, tagFilterSignature, isTagInvalidError } from '../../core/tagFilter';
import { ref, computed, onActivated, watch, inject } from 'vue';
import { useI18n } from 'vue-i18n';
import { Swiper, SwiperSlide } from 'swiper/vue';
import type { Swiper as SwiperType } from 'swiper';
import 'swiper/swiper-bundle.css';
import { ai } from '../../core/store';
import { getVideoList as api_getVideoList } from '../../core/api';
import loadingHuawu from '../loadingHuawu.vue';
import errorHuawu from '../errorHuawu.vue';
import { showShortToast } from '../../core/toast';
import { createPagePrefetcher, isNearScrollBottom, schedulePreloadFill } from '../../composables/usePagePrefetcher';
import type { VInfiniteScroll } from 'vuetify/components'

const aiStore = ai();
const { t } = useI18n();

const tab = ref<'date' | 'trending' | 'popularity' | 'views' | 'likes'>('date');
const tabArray = computed(() => [
  { value: 'date', text: t('home.video.sortTabs.date') },
  { value: 'trending', text: t('home.video.sortTabs.trending') },
  { value: 'popularity', text: t('home.video.sortTabs.popularity') },
  { value: 'views', text: t('home.video.sortTabs.views') },
  { value: 'likes', text: t('home.video.sortTabs.likes') },
]);

interface ListItem {
  id: string;
  title: string;
  img: string;
  author: string;
  time: string;
  viewNum: number;
  likeNum: number;
  longNum: number;
  isR18: boolean;
  tags: string[];
}

const videoList = ref<ListItem[][]>(Array.from({ length: tabArray.value.length }, () => []));
let page: number[] = new Array(tabArray.value.length).fill(0);
const listMore = ref<boolean[]>(new Array(tabArray.value.length).fill(false))

// 加载更多失败标记
const loadMoreFailed = ref<boolean[]>(new Array(tabArray.value.length).fill(false))

// 每个tab的加载状态：'failed' | 'empty' | 'loading' | 'success'
type ListState = 'failed' | 'empty' | 'loading' | 'success';
const state = ref<ListState[]>(new Array(tabArray.value.length).fill('loading'));

// 标签筛选：包含标签交给服务端按 AND 过滤，排除标签在本地过滤
const filter = tagFilter();
const hasMorePages = ref<boolean[]>(new Array(tabArray.value.length).fill(true));

// 全局时间筛选条件（对所有tab生效），格式：'2026' 或 '2026-1'，undefined表示全部年份
const dateFilter = ref<string | undefined>(undefined);

// 每个 tab 独立的单页后台预取器与在途追加 Promise（须在 immediate watch 之前初始化）
const prefetchers = Array.from({ length: tabArray.value.length }, (_, i) =>
  createPagePrefetcher<ListItem>((targetPage) => fetchVideoPage(i, targetPage))
);
const activeLoads = new Array<Promise<ListItem[] | null> | null>(tabArray.value.length).fill(null);

// 已应用的筛选条件数量（标签 + 日期），用于图标角标
const filterCount = computed(() => filter.include.length + filter.exclude.length + (dateFilter.value ? 1 : 0));

let showBeen = false;
let lastAppliedFilterSig = tagFilterSignature(filter.include, filter.exclude);
const homeTab = inject('isTab') as { value: 'video' | 'image' | 'subscribe' | 'forum' | 'my' };

// 跨页面 / 跨 Tab 修改全局 tagFilter 后，回到本页时同步刷新列表
function syncFilterIfChanged() {
  const currentSig = tagFilterSignature(filter.include, filter.exclude);
  if (showBeen && currentSig !== lastAppliedFilterSig) {
    lastAppliedFilterSig = currentSig;
    refreshData();
  }
}

watch(() => homeTab.value, (val) => {
  if (val === 'video') {
    if (!showBeen) {
      lastAppliedFilterSig = tagFilterSignature(filter.include, filter.exclude);
      initGetVideoListData();
      showBeen = true;
    } else {
      syncFilterIfChanged();
    }
  }
}, { immediate: true });

// 注入刷新令牌
const refreshToken = inject('refreshToken') as { value: number };
// 监听刷新令牌变化，执行刷新
watch(refreshToken, () => {
  console.log('刷新视频');
  refreshData();
});

const listRefs = ref<InstanceType<typeof VInfiniteScroll>[]>([]);;
let scrollTopArray: number[] = new Array(tabArray.value.length).fill(0);

const setListRef = (el: any, index: number) => {
  if (el) {
    listRefs.value[index] = el as InstanceType<typeof VInfiniteScroll>;
  }
};

const handleScroll = (index: number, event: Event) => {
  const target = event.target as HTMLElement;
  if (target) {
    scrollTopArray[index] = target.scrollTop;
    if (isNearScrollBottom(target)) preloadNextPage(index);
  }
};

// --- Swiper 联动逻辑 ---
const swiperInstance = ref<SwiperType | null>(null);

const onSwiper = (swiper: SwiperType) => {
  swiperInstance.value = swiper;
};

// 1. 监听 tab 变化，控制 Swiper 切换
watch(tab, (newVal) => {
  if (swiperInstance.value) {
    const targetIndex = tabArray.value.findIndex(item => item.value === newVal);
    // 防止滑动 swiper 触发 tab 改变后，又触发 watch 导致的互相死循环
    if (targetIndex !== -1 && swiperInstance.value.activeIndex !== targetIndex) {
      swiperInstance.value.slideTo(targetIndex);
    }
  }
  // 按需加载数据逻辑 - 只有在没有数据且状态不是失败或空时才跳过
  initGetVideoListData();
});

// 2. 监听 Swiper 滑动，反控 tab 变化
const onSlideChange = (swiper: SwiperType) => {
  const targetItem = tabArray.value[swiper.activeIndex];
  if (targetItem && tab.value !== targetItem.value) {
    tab.value = targetItem.value as any;
  }
};
// --- End Swiper 联动逻辑 ---

onActivated(() => {
  // 遍历所有 tab，恢复其保存的位置
  listRefs.value.forEach((el, index) => {
    if (el)
      el.$el.scrollTop = scrollTopArray[index];
  });
  if (homeTab.value === 'video') syncFilterIfChanged();
});

// 滚近底部（距底 <= 目标预加载屏数）时提前消费预取页，失败时静默交由底部无限滚动兜底重试
function preloadNextPage(index: number) {
  if (state.value[index] !== 'success' || listMore.value[index] || activeLoads[index]) return;
  const token = prefetchers[index].getToken();
  getVideoList(index, true).then((res) => {
    if (res === null || token !== prefetchers[index].getToken()) return;
    if (res.length === 0 && !hasMorePages.value[index]) listMore.value[index] = true;
  }).catch(() => {});
}

// 初始获取视频列表数据
function initGetVideoListData() {
  const tabIndex = tabArray.value.findIndex(item => item.value === tab.value);
  if (state.value[tabIndex] === 'loading') {
    const token = prefetchers[tabIndex].getToken();
    getVideoList(tabIndex).then((res) => {
      if (res === null || token !== prefetchers[tabIndex].getToken()) return;
      if (res.length > 0 || hasMorePages.value[tabIndex])
        state.value[tabIndex] = 'success';
      else
        state.value[tabIndex] = 'empty';
    }).catch(() => {
      if (token === prefetchers[tabIndex].getToken()) state.value[tabIndex] = 'failed';
    });
  }
}
// 刷新数据：筛选条件对所有 tab 生效，全部重置，切到哪个 tab 再按需加载
function refreshData() {
  lastAppliedFilterSig = tagFilterSignature(filter.include, filter.exclude);
  const tabIndex = tabArray.value.findIndex(item => item.value === tab.value);
  prefetchers.forEach(p => p.reset());
  activeLoads.fill(null);
  videoList.value = videoList.value.map(() => []);
  page = new Array(tabArray.value.length).fill(0);
  hasMorePages.value = new Array(tabArray.value.length).fill(true);
  listMore.value = new Array(tabArray.value.length).fill(false);
  loadMoreFailed.value = new Array(tabArray.value.length).fill(false);
  state.value = new Array(tabArray.value.length).fill('loading');
  if (tabIndex !== -1) {
    // 重新获取数据
    const token = prefetchers[tabIndex].getToken();
    getVideoList(tabIndex).then((res) => {
      if (res === null || token !== prefetchers[tabIndex].getToken()) return;
      if (res.length > 0 || hasMorePages.value[tabIndex])
        state.value[tabIndex] = 'success';
      else
        state.value[tabIndex] = 'empty';
    }).catch(() => {
      if (token === prefetchers[tabIndex].getToken()) state.value[tabIndex] = 'failed';
    });
  }
}
// 点击错误图片刷新数据
function handleErrorClick(index: number) {
  const tabIndex = tabArray.value.findIndex(item => item.value === tab.value);
  if (tabIndex === index) {
    refreshData();
  }
}
// 下滑列表到底追加数据
async function loadMoreData({ done }: any, index: number) {
  const token = prefetchers[index].getToken();
  getVideoList(index).then((res) => {
    if (res === null || token !== prefetchers[index].getToken()) return;
    if (res.length > 0) done('ok');
    else if (hasMorePages.value[index]) {
      // 这一页全被排除规则隐藏，但服务器还有下一页，继续允许滚动加载
      done('ok');
    } else {
      listMore.value[index] = true;
      done('empty');
    }
  }).catch(() => {
    if (token !== prefetchers[index].getToken()) return;
    loadMoreFailed.value[index] = true;
    done('error');
  });
}
// 拉取指定页视频列表（供预取器与实时加载共用）
async function fetchVideoPage(tabNum: number, targetPage: number): Promise<ListItem[]> {
  const sort = tabArray.value[tabNum].value;
  const date = dateFilter.value; // 使用全局时间筛选条件
  const include = filter.include;
  const res = await api_getVideoList(targetPage, sort, aiStore.value, date, undefined, include);
  console.log(`获取视频列表 - Tab:${tabNum}, Page:${targetPage}, Sort:${sort}, Date:${date}, Include:${include.join(',')}`);
  if (!res.ok) throw new Error(`状态码：${res.status}, 错误信息：${res.statusText}`);
  const results = res.data.results;
  if (!Array.isArray(results) || results.length === 0) return [];
  return results.map((item: any) => ({
    id: item.id,
    title: item.title,
    img: item.file ? `https://i.iwara.tv/image/thumbnail/${item.file.id}/thumbnail-${String(item.thumbnail).padStart(2, '0')}.jpg` : 'file-loss',
    author: item.user?.name || item.user?.username || 'Unknown',
    time: item.createdAt,
    viewNum: item.numViews || 0,
    likeNum: item.numLikes || 0,
    longNum: item.file?.duration ?? 0,
    isR18: item.rating === 'ecchi' || item.rating === 'r18',
    tags: tagIds(item.tags)
  }));
}
// 获取视频列表（优先消费预取缓冲，并静默预取下一页；并发调用复用同一在途 Promise）
function getVideoList(tabNum: number, silent = false): Promise<ListItem[] | null> {
  if (activeLoads[tabNum]) return activeLoads[tabNum]!;
  const token = prefetchers[tabNum].getToken();
  const promise = (async () => {
    try {
      for (let attempt = 0; attempt < 4; attempt++) {
        const rawVideos = await prefetchers[tabNum].loadPage(page[tabNum]);
        if (rawVideos === null || token !== prefetchers[tabNum].getToken()) return null;
        if (rawVideos.length === 0) {
          hasMorePages.value[tabNum] = false;
          return [];
        }
        page[tabNum]++;
        const visible = rawVideos.filter((item: ListItem) =>
          matchesTagFilter(item.tags, filter.include, filter.exclude)
        );
        if (visible.length > 0) {
          videoList.value[tabNum] = [...videoList.value[tabNum], ...visible];
          prefetchers[tabNum].prefetch(page[tabNum]);
          schedulePreloadFill(() => listRefs.value[tabNum]?.$el, () => preloadNextPage(tabNum));
          return visible;
        }
      }
      prefetchers[tabNum].prefetch(page[tabNum]);
      return [];
    } catch (error) {
      console.error(`获取视频列表失败:`, error);
      if (!silent) {
        showShortToast(
          filter.include.length > 0 && isTagInvalidError(error) ? t('filter.tagInvalid') : '获取视频列表失败'
        );
      }
      throw error;
    } finally {
      if (activeLoads[tabNum] === promise) activeLoads[tabNum] = null;
    }
  })();
  activeLoads[tabNum] = promise;
  return promise;
}

// 筛选抽屉引用
const filterDrawerRef = ref<InstanceType<typeof FilterDrawer> | null>(null);

// 打开筛选抽屉
function openFilterDrawer() {
  filterDrawerRef.value?.openDrawer();
}

// 筛选确认回调：日期与标签都已写入状态，刷新全部 tab
function handleFilterConfirm(dateParam: string | undefined) {
  console.log('视频 - 筛选变更:', dateParam, '包含:', filter.include, '排除:', filter.exclude);
  dateFilter.value = dateParam;
  refreshData();
}

</script>
<template>
  <div>
    <div class="top">
      <searchBar />
      <div class="tabs">
        <div class="tabs-elements">
          <!-- 保留 Vuetix Tabs 头部 -->
          <v-tabs class="left" v-model="tab" color="#00796B" align-tabs="center" density="compact" grow>
            <v-tab v-for="item in tabArray" :value="item.value" :key="`tabs_${item.value}`">
              {{ item.text }}
            </v-tab>
          </v-tabs>
          
          <!-- 筛选入口 -->
          <div class="rigth" :class="{ active: filter.active || filterCount > 0 }" @click="openFilterDrawer">
            <FilterIcon :count="filterCount" />
          </div>
        </div>
        <v-divider></v-divider>
      </div>
    </div>
    
    <!-- 筛选抽屉：日期 + 包含/排除标签 -->
    <FilterDrawer ref="filterDrawerRef" v-model="dateFilter" @confirm="handleFilterConfirm" />
    
    <!-- 替换为 Swiper -->
    <swiper class="tabs-window" :slides-per-view="1" :space-between="0" @swiper="onSwiper"
      @slide-change="onSlideChange">
      <swiper-slide v-for="(item, i) in tabArray" :key="`tabs-window_${item.value}`">
        <div v-if="state[i] === 'failed'" class="loading" @click="handleErrorClick(i)">
          <errorHuawu>{{ t('home.video.loadFailedFull') }}</errorHuawu>
        </div>
        <div v-else-if="state[i] === 'empty'" class="loading" @click="handleErrorClick(i)">
          <errorHuawu>{{ t('home.video.emptyFull') }}</errorHuawu>
        </div>
        <div v-else-if="state[i] === 'loading'" class="loading">
          <loadingHuawu>{{ t('home.video.loading') }}</loadingHuawu>
        </div>
        <v-infinite-scroll v-else color="#00796B" @load="(state) => loadMoreData(state, i)" :disabled="listMore[i]"
          class="list-view" :ref="(el) => setListRef(el, i)" @scroll="(e: Event) => handleScroll(i, e)">
          <div class="grid">
            <template v-for="(listItem, index) in videoList[i]" :key="listItem.id">
              <cardButton type="video" :data="{
                id: listItem.id,
                title: listItem.title,
                img: listItem.img,
                author: listItem.author,
                time: listItem.time,
                viewNum: listItem.viewNum,
                likeNum: listItem.likeNum,
                longNum: listItem.longNum,
                isR18: listItem.isR18
              }" />
            </template>
          </div>
          <template v-slot:error="{ props }">
            <div class="load-more-failed">
              <span>{{ t('home.video.loadFailed') }}</span>
              <span class="retry-btn" v-bind=props>{{ t('home.video.retry') }}</span>
            </div>
          </template>
          <template v-slot:empty>
            <div class="listEnd">
              {{ t('home.video.reachedBottom') }}
            </div>
          </template>
        </v-infinite-scroll>
      </swiper-slide>
    </swiper>
  </div>
</template>
<style lang="scss" scoped>
@use '../../assets/mixins' as *;

.top {
  position: absolute;
  width: 100%;
  top: 0;
  z-index: 500;
  backdrop-filter: blur(10px);

  .tabs {
    background-color: var(--color-white-80);
    box-shadow: var(--shadow-tab-bar);

    .tabs-elements {
      display: flex;

      .left {
        flex: 1;
      }

      .rigth {
        width: 36px;
        display: flex;
        justify-content: center;
        align-items: center;
        cursor: pointer;
        color: var(--color-text-muted);
        
        &.active {
          color: var(--color-text-primary);
        }

        &:active {
          opacity: 0.6;
        }
      }
    }

    .v-tabs--density-compact {
      --v-tabs-height: 40px;
    }

    :deep(.v-tab) {
      min-width: 0 !important;
      color: var(--color-text-muted);

      &.v-tab--selected {
        color: var(--color-primary);
      }
    }

    :deep(.v-divider) {
      border-color: var(--color-border-divider) !important;
    }
  }
}

/* Swiper 容器样式替换原 .tabs-window */
.tabs-window {
  z-index: 1;
  width: 100%;
  height: 100%;

  :deep(.swiper-wrapper) {
    height: 100%;
  }

  :deep(.swiper-slide) {
    height: auto;
    overflow: hidden;
  }

  .list-view {
    --nav-bottom-height: 60px;
    $top: calc(env(safe-area-inset-top, 0) + 60px + 40px);
    $bottom: calc(env(safe-area-inset-bottom, 0) + var(--nav-bottom-height));
    height: calc(100vh - $top - 10px - $bottom);
    padding-top: calc($top + 10px);
    padding-bottom: $bottom;

    @include up(md) {
      --nav-bottom-height: 0px;
    }

    &::-webkit-scrollbar-track {
      margin: calc($top + 4px) 0 calc($bottom + 4px) 0;
    }

    .grid {
      display: grid;
      grid-template-columns: repeat(2, 1fr);
      gap: 10px;
      padding: 0 10px 0 10px;

      @include up(md) {
        grid-template-columns: repeat(4, 1fr);
      }

      @include up(xl) {
        grid-template-columns: repeat(6, 1fr);
      }

      @include up(xxl) {
        grid-template-columns: repeat(8, 1fr);
      }

      >* {
        content-visibility: auto;
        contain-intrinsic-size: 0 180px;
      }
    }
  }
}

.loading {
  height: 100vh;
  display: flex;
  flex-direction: column;
  justify-content: center;
  align-items: center;
}

.listEnd {
  color: var(--color-text-muted-light);
  padding: 4px 0;
}

.load-more-failed {
  text-align: center;
  padding: 10px 0;
  color: var(--color-text-muted-light);
  font-size: 0.9rem;

  .retry-btn {
    color: var(--color-retry-btn);
    cursor: pointer;

    &:hover {
      opacity: 0.8;
      text-decoration: underline;
    }
  }
}
</style>