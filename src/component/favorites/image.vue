<script setup lang="ts">
import { ref, computed, onActivated, onDeactivated } from 'vue';
import { ai } from '../../core/store';
import { getFavoritesImageList } from '../../core/api';
import { showShortToast } from '../../core/toast';
import { createPagePrefetcher, isNearScrollBottom, schedulePreloadFill } from '../../composables/usePagePrefetcher';
import MediaItem from '../MediaItem.vue';
import loadingHuawu from '../loadingHuawu.vue';
import errorHuawu from '../errorHuawu.vue';

const aiStore = ai();
// 定义列表项接口
interface ListItem {
  id: string;
  title: string;
  img: string;
  author: string;
  createTime: string;
  longNum: number;
  isR18: boolean;
  ai: boolean; // 是否为AI站（依据 API 返回的 siteId 判定）
  dateText: string;
  timestamp?: number;
}

const imageFavorites = ref<ListItem[]>([]);
const imagePage = ref(0);
const pageSize = 32;
const imageIsLoading = ref(false);
const imageHasFinished = ref(false);

// 加载更多失败标记
const imageLoadMoreFailed = ref(false);

// 聚合状态：'failed' | 'empty' | 'loading' | 'success'
type ListState = 'failed' | 'empty' | 'loading' | 'success';
const imageState = ref<ListState>('loading');

// 拉取指定页插画收藏
async function fetchFavoritesImagePage(targetPage: number): Promise<ListItem[]> {
  const res = await getFavoritesImageList(targetPage, aiStore.value);
  if (!res.ok) throw new Error(`状态码：${res.status}, 错误信息：${res.statusText}`);
  if (!res.data.results || res.data.results.length === 0) return [];
  return res.data.results.map((item: any) => ({
    id: item.image.id,
    title: item.image.title,
    img: item.image.thumbnail ? `https://i.iwara.tv/image/thumbnail/${item.image.thumbnail.id}/${item.image.thumbnail.id}.jpg` : 'file-loss',
    author: item.image.user?.name || item.image.user?.username || 'Unknown',
    createTime: item.image.createdAt,
    longNum: item.image.numImages || 0,
    isR18: item.image.rating === 'ecchi' || item.image.rating === 'r18',
    ai: item.image.siteId === 'iwara_ai', // 是否为AI站（依据 API 返回的 siteId 判定）
    dateText: item.createdAt.split('T')[0], // 使用 createdAt 作为收藏日期
    timestamp: new Date(item.createdAt).getTime() // 保留完整时间戳用于显示时间
  }));
}

const prefetcher = createPagePrefetcher<ListItem>(fetchFavoritesImagePage);
let activeLoad: Promise<boolean> | null = null;

// 追加下一页数据（供 @scroll 提前触发与 @load 兜底共享同一在途 Promise）
function appendNextImagePage(silent = false): Promise<boolean> {
  if (activeLoad) return activeLoad;
  imageIsLoading.value = true;
  const token = prefetcher.getToken();
  const promise = (async () => {
    try {
      const newItems = await prefetcher.loadPage(imagePage.value);
      if (newItems === null || token !== prefetcher.getToken()) return false;

      if (newItems.length > 0) {
        if (imagePage.value === 0 && imageState.value === 'loading') imageState.value = 'success';
        imageFavorites.value = [...imageFavorites.value, ...newItems];
        imagePage.value++;
        prefetcher.prefetch(imagePage.value);
        schedulePreloadFill(() => imageListView.value?.$el, () => {
          if (imageState.value === 'success' && !imageHasFinished.value && !activeLoad)
            appendNextImagePage(true).catch(() => {});
        });
        return true;
      } else {
        imageHasFinished.value = true;
        if (imagePage.value === 0 && imageState.value === 'loading') imageState.value = 'empty';
        return false;
      }
    } catch (error) {
      if (token !== prefetcher.getToken()) return false;
      console.error('加载插画收藏失败:', error);
      if (!silent) {
        showShortToast('加载插画收藏失败');
        if (imagePage.value === 0 && imageState.value === 'loading')
          imageState.value = 'failed';
        else
          imageLoadMoreFailed.value = true;
      }
      throw error;
    } finally {
      if (activeLoad === promise) activeLoad = null;
      if (token === prefetcher.getToken()) imageIsLoading.value = false;
    }
  })();
  activeLoad = promise;
  return promise;
}

// 加载更多插画数据
const loadMoreImageData = async ({ done }: any = { done: () => { } }) => {
  if (imageHasFinished.value) {
    done('empty');
    return;
  }
  const token = prefetcher.getToken();
  try {
    const hasMore = await appendNextImagePage(false);
    if (token !== prefetcher.getToken()) return;
    done(hasMore ? 'ok' : 'empty');
  } catch {
    if (token !== prefetcher.getToken()) return;
    done('error');
  }
};

// 内部加载函数（用于初始化和刷新）
const loadImageDataInternal = async () => {
  await loadMoreImageData();
};

// 刷新数据
const refreshData = () => {
  prefetcher.reset();
  activeLoad = null;
  imageIsLoading.value = false;
  // 清空插画列表数据
  imageFavorites.value = [];
  imagePage.value = 0;
  imageHasFinished.value = false;
  imageLoadMoreFailed.value = false;
  imageState.value = 'loading';

  // 重新加载第一页
  loadImageDataInternal();
};

// 点击错误图片刷新数据
const handleErrorClick = () => {
  refreshData();
};

// 按日期分组数据（使用 computed 缓存结果，避免每次渲染都重新计算）
const groupedImageFavorites = computed(() => {
  const grouped: Record<string, ListItem[]> = {};

  // 创建副本进行排序，避免修改原数组
  const sortedItems = [...imageFavorites.value].sort((a, b) =>
    new Date(b.dateText).getTime() - new Date(a.dateText).getTime()
  );

  // 按日期分组
  sortedItems.forEach(item => {
    if (!grouped[item.dateText]) {
      grouped[item.dateText] = [];
    }
    grouped[item.dateText].push(item);
  });

  return grouped;
});

const imageListView = ref();
let imageScrollTop = 0;

// 处理滚动事件
function handleImageScroll(event: Event): void {
  const target = event.target as HTMLElement;
  if (target) {
    imageScrollTop = target.scrollTop;
    if (imageState.value === 'success' && !imageHasFinished.value && !activeLoad && isNearScrollBottom(target))
      appendNextImagePage(true).catch(() => {});
  }
}

// 页面激活时恢复滚动位置
onActivated(() => {
  if (imageListView.value && imageListView.value.$el) {
    imageListView.value.$el.scrollTop = imageScrollTop;
  }
});

// 页面停用时保存滚动位置（已在handleImageScroll中实时保存）
onDeactivated(() => {
  // 滚动位置已在滚动事件中实时保存，这里可以执行其他清理操作
});

// 暴露刷新方法供父组件调用
defineExpose({
  refreshData
});

// 初始加载第一页数据
loadImageDataInternal();
</script>

<template>
  <!-- 加载状态 -->
  <div v-if="imageState === 'loading'" class="loading">
    <loadingHuawu>数据加载中</loadingHuawu>
  </div>

  <!-- 加载失败状态 -->
  <div v-else-if="imageState === 'failed'" class="loading" @click="handleErrorClick">
    <errorHuawu>插画收藏加载失败了喵~</errorHuawu>
  </div>

  <!-- 空数据状态 -->
  <div v-else-if="imageState === 'empty'" class="loading" @click="handleErrorClick">
    <errorHuawu>暂无插画收藏</errorHuawu>
  </div>

  <!-- 成功加载状态 -->
  <v-infinite-scroll v-else ref="imageListView" color="#00796B" @load="loadMoreImageData" :disabled="imageHasFinished"
    @scroll="handleImageScroll" class="list-view">
    <div v-for="(groupItems, date) in groupedImageFavorites" :key="date" class="date-group">
      <div class="date-header">{{ date === new Date().toISOString().split('T')[0] ? '今天' : date }}</div>
      <v-list lines="two" class="pa-0">
        <MediaItem v-for="item in groupItems" :key="item.id" :item="item" type="image" />
      </v-list>
    </div>

    <!-- 加载失败提示 -->
    <template v-slot:error="{ props }">
      <div class="load-more-failed">
        <span>加载失败，</span>
        <span class="retry-btn" v-bind="props">点击重试</span>
      </div>
    </template>

    <!-- 已到底部提示 -->
    <template v-slot:empty>
      <div class="listEnd">
        已经到底了喵~
      </div>
    </template>
  </v-infinite-scroll>
</template>

<style lang="scss" scoped>
.list-view {
  $top: calc(env(safe-area-inset-top, 0) + 60px + 40px);
  $bottom: calc(env(safe-area-inset-bottom, 0));
  height: 100vh;
  padding-top: $top;
  padding-bottom: $bottom;
  overflow: auto;

  &::-webkit-scrollbar-track {
    margin: calc($top + 4px) 0 calc($bottom + 4px) 0;
  }

  .date-group {
    .date-header {
      padding: 12px 16px 8px;
      background-color: var(--color-bg-section-alt);
      font-size: 0.8rem;
      color: var(--color-text-placeholder);
      font-weight: 500;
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