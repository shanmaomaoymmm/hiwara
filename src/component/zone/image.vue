<script setup lang="ts">
import cardButton from '../../component/cardButton.vue';
import { ref, watch, inject } from 'vue';
import { useI18n } from 'vue-i18n';
import { ai } from '../../core/store';
import { getImageList as api_getImageList } from '../../core/api';
import loadingHuawu from '../loadingHuawu.vue';
import errorHuawu from '../errorHuawu.vue';
import { showShortToast } from '../../core/toast';
import { createPagePrefetcher, isNearScrollBottom, schedulePreloadFill } from '../../composables/usePagePrefetcher';

const aiStore = ai();
const { t } = useI18n();

defineOptions({
  name: 'ImageList'
})

const props = defineProps(['uid'])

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
}

const listView = ref<any>(null);
const imageList = ref<ListItem[]>([]);
let imageListPage = 0;
const imageListMore = ref(false); // 插画加载到底
const imageLoadMoreFailed = ref(false); // 插画加载失败

// 聚合状态：'failed' | 'empty' | 'loading' | 'success'
type ListState = 'failed' | 'empty' | 'loading' | 'success';
const imageState = ref<ListState>('loading');

// 拉取指定页用户插画
async function fetchImagePage(targetPage: number): Promise<ListItem[]> {
  const res = await api_getImageList(targetPage, 'date', aiStore.value, undefined, props.uid);
  if (!res.ok) throw new Error(`状态码：${res.status}, 错误信息：${res.statusText}`);
  if (!res.data.results || res.data.results.length === 0) return [];
  return res.data.results.map((item: any) => ({
    id: item.id,
    title: item.title,
    img: item.thumbnail ? `https://i.iwara.tv/image/thumbnail/${item.thumbnail.id}/${item.thumbnail.id}.jpg` : 'file-loss',
    author: item.user?.name || item.user?.username || 'Unknown',
    time: item.createdAt,
    viewNum: item.numViews || 0,
    likeNum: item.numLikes || 0,
    longNum: item.numImages || 0,
    isR18: item.rating === 'ecchi' || item.rating === 'r18'
  }));
}

const prefetcher = createPagePrefetcher<ListItem>(fetchImagePage);
let activeLoad: Promise<ListItem[] | null> | null = null;

function handleScroll(e: Event): void {
  const target = e.target as HTMLElement;
  if (imageState.value === 'success' && !imageListMore.value && !activeLoad && isNearScrollBottom(target)) {
    const token = prefetcher.getToken();
    getImageList(true).then((res) => {
      if (res === null || token !== prefetcher.getToken()) return;
      if (res.length === 0) imageListMore.value = true;
    }).catch(() => {});
  }
}

// 监听 uid 变化，重新加载数据
watch(() => props.uid, () => {
  refreshData();
}, { immediate: true });

// 注入刷新令牌，AI 状态切换后重新获取数据
const refreshToken = inject('refreshToken') as { value: number };
watch(refreshToken, () => {
  refreshData();
});

// 刷新数据
function refreshData() {
  prefetcher.reset();
  activeLoad = null;
  // 清空插画列表数据
  imageList.value = [];
  imageListPage = 0;
  imageListMore.value = false;
  imageLoadMoreFailed.value = false;
  imageState.value = 'loading';
  // 获取插画列表数据
  const token = prefetcher.getToken();
  getImageList().then((res) => {
    if (res === null || token !== prefetcher.getToken()) return;
    if (res.length > 0)
      imageState.value = 'success';
    else
      imageState.value = 'empty';
  }).catch(() => {
    if (token === prefetcher.getToken()) imageState.value = 'failed';
  });
}

// 点击错误图片刷新数据
function handleImageErrorClick() {
  refreshData();
}

// 下滑列表到底追加数据
async function imageListHandleScrollToEnd({ done }: any) {
  const token = prefetcher.getToken();
  getImageList().then((res) => {
    if (res === null || token !== prefetcher.getToken()) return;
    if (res.length > 0) done('ok');
    else {
      imageListMore.value = true;
      done('empty');
    }
  }).catch(() => {
    if (token !== prefetcher.getToken()) return;
    imageLoadMoreFailed.value = true;
    done('error');
  });
}

// 获取插画列表
function getImageList(silent = false): Promise<ListItem[] | null> {
  if (activeLoad) return activeLoad;
  const token = prefetcher.getToken();
  const promise = (async () => {
    try {
      const newImages = await prefetcher.loadPage(imageListPage);
      if (newImages === null || token !== prefetcher.getToken()) return null;
      if (newImages.length > 0) {
        imageList.value = [...imageList.value, ...newImages];
        imageListPage++;
        prefetcher.prefetch(imageListPage);
        schedulePreloadFill(() => listView.value?.$el, () => {
          if (imageState.value === 'success' && !imageListMore.value && !activeLoad)
            getImageList(true).catch(() => {});
        });
      }
      return newImages;
    } catch (error) {
      console.error(`获取插画列表失败:`, error);
      if (!silent) showShortToast(t('common.fetchImageListFailed'));
      throw error;
    } finally {
      if (activeLoad === promise) activeLoad = null;
    }
  })();
  activeLoad = promise;
  return promise;
}
</script>

<template>
  <div class="list-content">
    <div v-if="imageState === 'failed'" class="loading" @click="handleImageErrorClick">
      <errorHuawu>插画列表加载失败了喵~</errorHuawu>
    </div>
    <div v-else-if="imageState === 'empty'" class="loading" @click="handleImageErrorClick">
      <errorHuawu>暂无插画内容</errorHuawu>
    </div>
    <div v-else-if="imageState === 'loading'" class="loading">
      <loadingHuawu>数据加载中</loadingHuawu>
    </div>
    <v-infinite-scroll v-else ref="listView" color="#00796B" @load="imageListHandleScrollToEnd" :disabled="imageListMore"
      class="list-view" @scroll="handleScroll">
      <div class="grid">
        <template v-for="item in imageList" :key="item.id">
          <cardButton type="image" :data="{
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
        <div class="listEnd">
          已经到底了
        </div>
      </template>
    </v-infinite-scroll>
  </div>
</template>

<style lang="scss" scoped>
@use '../../assets/mixins' as *;

.list-view {
  overflow-y: auto;
  padding-top: 10px;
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

.loading {
  padding: 9vh 0;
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
    color: var(--color-primary);
    cursor: pointer;

    &:hover {
      opacity: 0.8;
      text-decoration: underline;
    }
  }
}
</style>