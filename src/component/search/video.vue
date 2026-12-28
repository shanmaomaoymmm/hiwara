<script setup lang="ts">
import { onActivated, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import cardButton from '../cardButton.vue';
import { ai } from '../../core/store';
import { search, searchVideoByTag } from '../../core/api/video';
import { tagFilter, matchesTagFilter, tagIds, isTagInvalidError } from '../../core/tagFilter';
import loadingHuawu from '../loadingHuawu.vue';
import errorHuawu from '../errorHuawu.vue';
import { showShortToast } from '../../core/toast';
import { createPagePrefetcher, isNearScrollBottom, schedulePreloadFill } from '../../composables/usePagePrefetcher';
import type { VInfiniteScroll } from 'vuetify/components'

const aiStore = ai();
const { t } = useI18n();

const props = defineProps<{
  keyword: string;
  // 搜索方式：keyword = 关键词搜索（/search），tag = 标签搜索（/videos?tags=）
  searchType?: 'keyword' | 'tag';
}>();

interface VideoItem {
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

const videoResult = ref<VideoItem[]>([]);
const videoPage = ref(0);
const videoLoadMoreFailed = ref(false);
const videoIsLoading = ref(false);
const videoHasFinished = ref(false);

// 标签筛选：标签模式把包含标签并入 tags 参数，两种模式都在本地过滤排除项
const filter = tagFilter();

type ListState = 'failed' | 'empty' | 'loading' | 'success';
const videoState = ref<ListState>('loading');

const listView = ref<InstanceType<typeof VInfiniteScroll>>();
let scrollTop = 0;

// 拉取指定页搜索视频
async function fetchVideoPage(targetPage: number): Promise<VideoItem[]> {
  const include = filter.include;
  // 标签模式：包含标签并入服务器 tags 参数（AND）；关键词模式：包含标签在本地校验
  const tags = [...new Set([props.keyword, ...include].filter(Boolean))];
  if (props.searchType === 'tag' && tags.length === 0) return [];

  const res = props.searchType === 'tag'
    ? await searchVideoByTag(tags, targetPage, aiStore.value)
    : await search(props.keyword, targetPage, 'videos', aiStore.value);
  console.log('视频搜索 API 返回值:', res);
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

const prefetcher = createPagePrefetcher<VideoItem>(fetchVideoPage);
let activeLoad: Promise<boolean> | null = null;

// 重置结果状态（重置预取器代际号以丢弃在途旧响应）
function resetResult() {
  prefetcher.reset();
  activeLoad = null;
  videoIsLoading.value = false;
  videoResult.value = [];
  videoPage.value = 0;
  videoHasFinished.value = false;
  videoLoadMoreFailed.value = false;
  videoState.value = 'loading';
}

// 追加下一页数据（供 @scroll 提前触发与 @load 兜底共享同一在途 Promise）
function appendNextVideoPage(silent = false): Promise<boolean> {
  if (activeLoad) return activeLoad;
  videoIsLoading.value = true;
  const token = prefetcher.getToken();
  const promise = (async () => {
    try {
      for (let attempt = 0; attempt < 4; attempt++) {
        const rawVideos = await prefetcher.loadPage(videoPage.value);
        if (rawVideos === null || token !== prefetcher.getToken()) return false;
        if (rawVideos.length === 0) {
          videoHasFinished.value = true;
          if (videoState.value === 'loading') videoState.value = videoResult.value.length > 0 ? 'success' : 'empty';
          return false;
        }
        videoPage.value++;
        const visible = rawVideos.filter((item: VideoItem) =>
          matchesTagFilter(item.tags, filter.include, filter.exclude)
        );
        if (visible.length > 0) {
          videoResult.value = [...videoResult.value, ...visible];
          videoLoadMoreFailed.value = false;
          if (videoState.value === 'loading') videoState.value = 'success';
          prefetcher.prefetch(videoPage.value);
          schedulePreloadFill(() => listView.value?.$el, () => {
            if (videoState.value === 'success' && !videoHasFinished.value && !activeLoad)
              appendNextVideoPage(true).catch(() => {});
          });
          return true;
        }
      }
      videoLoadMoreFailed.value = false;
      if (videoState.value === 'loading') videoState.value = 'success';
      prefetcher.prefetch(videoPage.value);
      return true;
    } catch (error) {
      if (token !== prefetcher.getToken()) return false;
      console.error('加载视频搜索结果失败:', error);
      if (!silent) {
        const isInvalidTag = props.searchType === 'tag' && filter.include.length > 0 && isTagInvalidError(error);
        showShortToast(isInvalidTag ? t('filter.tagInvalid') : t('search.loadingVideoFailed'));
        if (videoPage.value === 0 && videoState.value === 'loading')
          videoState.value = 'failed';
        else
          videoLoadMoreFailed.value = true;
      }
      throw error;
    } finally {
      if (activeLoad === promise) activeLoad = null;
      if (token === prefetcher.getToken()) videoIsLoading.value = false;
    }
  })();
  activeLoad = promise;
  return promise;
}

// 加载更多视频数据
const loadMoreVideoData = async ({ done }: any = { done: () => { } }) => {
  if (videoHasFinished.value) {
    done('empty');
    return;
  }
  const token = prefetcher.getToken();
  try {
    const hasMore = await appendNextVideoPage(false);
    if (token !== prefetcher.getToken()) return;
    done(hasMore ? 'ok' : 'empty');
  } catch {
    if (token !== prefetcher.getToken()) return;
    done('error');
  }
};

// 执行搜索（当 keyword 变化时；纯标签筛选时 keyword 为空，也允许开始）
const startSearch = () => {
  if (videoState.value !== 'loading') return;
  if (props.keyword || filter.include.length > 0) {
    console.log('视频组件开始搜索:', props.keyword);
    resetResult();
    loadMoreVideoData();
  } else {
    videoHasFinished.value = true;
    videoState.value = 'empty';
  }
};

// 筛选条件变化后由父组件调用
const reload = () => {
  resetResult();
  loadMoreVideoData();
};

// 监听 keyword 变化，重新搜索
watch(() => props.keyword, (newKeyword) => {
  if (newKeyword && videoState.value !== 'loading') {
    console.log('视频组件关键词变化，重新搜索:', newKeyword);
    resetResult();
    loadMoreVideoData();
  }
});

// 监听搜索方式变化（关键词搜索 / 标签搜索），重新搜索
watch(() => props.searchType, () => {
  if (props.keyword && videoState.value !== 'loading') {
    console.log('视频组件搜索方式变化，重新搜索:', props.searchType, props.keyword);
    resetResult();
    loadMoreVideoData();
  }
});

defineExpose({
  startSearch,
  reload,
  reset: resetResult
});

// 点击错误图片刷新数据
const handleErrorClick = () => {
  resetResult();
  loadMoreVideoData();
};

// 滚动监听
function handleScroll(e: Event): void {
  const target = e.target as HTMLElement;
  scrollTop = target.scrollTop;
  if (videoState.value === 'success' && !videoHasFinished.value && !activeLoad && isNearScrollBottom(target))
    appendNextVideoPage(true).catch(() => {});
}
// 回到此页面时恢复滚动位置
onActivated(() => {
  if (listView.value)
    listView.value.$el.scrollTop = scrollTop;
});
</script>

<template>
  <div v-if="videoState === 'loading'" class="loading">
    <loadingHuawu>数据加载中</loadingHuawu>
  </div>
  <div v-else-if="videoState === 'failed'" class="loading" @click="handleErrorClick">
    <errorHuawu>视频列表加载失败了喵~</errorHuawu>
  </div>
  <div v-else-if="videoState === 'empty'" class="loading" @click="handleErrorClick">
    <errorHuawu>暂无视频内容</errorHuawu>
  </div>
  <v-infinite-scroll v-else color="#00796B" @load="loadMoreVideoData" :disabled="videoHasFinished" class="list-view"
    ref="listView" @scroll="handleScroll">
    <div class="grid">
      <template v-for="item in videoResult" :key="item.id">
        <cardButton type="video" :data="{
          id: item.id,
          title: item.title,
          img: item.img,
          author: item.author,
          time: item.time,
          viewNum: item.viewNum,
          likeNum: item.likeNum,
          longNum: item.longNum,
          isR18: item.isR18
        }" />
      </template>
    </div>
    <template v-slot:error="{ props }">
      <div class="load-more-failed">
        <span>加载失败，</span>
        <span class="retry-btn" v-bind=props>点击重试</span>
      </div>
    </template>
    <template v-slot:empty>
      <div class="listEnd">已经到底了喵~</div>
    </template>
  </v-infinite-scroll>
</template>

<style lang="scss" scoped>
.list-view {
  $top: calc(env(safe-area-inset-top, 0) + 60px + 36px);
  $bottom: calc(env(safe-area-inset-bottom, 0));
  height: calc(100vh - $top - 10px - $bottom);
  padding-top: calc($top + 10px);
  padding-bottom: $bottom;
  overflow: auto;

  &::-webkit-scrollbar-track {
    margin: calc($top + 4px) 0 calc($bottom + 4px) 0;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(2, 1fr);
    gap: 10px;
    padding: 0 10px 0 10px;

    >* {
      content-visibility: auto;
      contain-intrinsic-size: 0 180px;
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
  color: #757575;
  padding: 4px 0;
}

.load-more-failed {
  text-align: center;
  padding: 10px 0;
  color: #757575;
  font-size: 0.9rem;

  .retry-btn {
    color: #00796B;
    cursor: pointer;

    &:hover {
      opacity: 0.8;
      text-decoration: underline;
    }
  }
}
</style>
