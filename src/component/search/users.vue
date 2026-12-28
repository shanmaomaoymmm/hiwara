<script setup lang="ts">
import { onActivated, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { ai } from '../../core/store';
import { search } from '../../core/api/video';
import loadingHuawu from '../loadingHuawu.vue';
import errorHuawu from '../errorHuawu.vue';
import { showShortToast } from '../../core/toast';
import { createPagePrefetcher, isNearScrollBottom, schedulePreloadFill } from '../../composables/usePagePrefetcher';
import userListItem from '../friends/userListItem.vue';
import type { VInfiniteScroll } from 'vuetify/components'

const aiStore = ai();
const { t } = useI18n();

const props = defineProps<{
  keyword: string;
}>();

interface UserItem {
  uid: string;
  username: string;
  nickname: string;
  avatar: string;
}

const userResult = ref<UserItem[]>([]);
const userPage = ref(0);
const userLoadMoreFailed = ref(false);
const userIsLoading = ref(false);
const userHasFinished = ref(false);

type ListState = 'failed' | 'empty' | 'loading' | 'success';
const userState = ref<ListState>('loading');

const listView = ref<InstanceType<typeof VInfiniteScroll>>();
let scrollTop = 0;

// 拉取指定页搜索用户
async function fetchUserPage(targetPage: number): Promise<UserItem[]> {
  const res = await search(props.keyword, targetPage, 'users', aiStore.value);
  console.log('用户搜索 API 返回值:', res);
  if (!res.ok) throw new Error(`状态码：${res.status}, 错误信息：${res.statusText}`);
  if (!res.data.results || res.data.results.length === 0) return [];
  return res.data.results.map((item: any) => {
    // 构造头像URL，与 following.vue 的模式一致
    const avatarUrl = item.avatar
      ? `https://i.iwara.tv/image/avatar/${item.avatar.id || item.avatar}/${item.avatar.name || 'thumbnail-0.jpg'}`
      : 'no-avatar';

    return {
      uid: item.id,
      username: item.username,
      nickname: item.name,
      avatar: avatarUrl
    };
  });
}

const prefetcher = createPagePrefetcher<UserItem>(fetchUserPage);
let activeLoad: Promise<boolean> | null = null;

function resetResult() {
  prefetcher.reset();
  activeLoad = null;
  userIsLoading.value = false;
  userResult.value = [];
  userPage.value = 0;
  userHasFinished.value = false;
  userLoadMoreFailed.value = false;
  userState.value = 'loading';
}

// 追加下一页数据（供 @scroll 提前触发与 @load 兜底共享同一在途 Promise）
function appendNextUserPage(silent = false): Promise<boolean> {
  if (activeLoad) return activeLoad;
  userIsLoading.value = true;
  const token = prefetcher.getToken();
  const promise = (async () => {
    try {
      const newUsers = await prefetcher.loadPage(userPage.value);
      if (newUsers === null || token !== prefetcher.getToken()) return false;

      if (newUsers.length > 0) {
        if (userPage.value === 0 && userState.value === 'loading') userState.value = 'success';
        userResult.value = [...userResult.value, ...newUsers];
        userPage.value++;
        userLoadMoreFailed.value = false;
        prefetcher.prefetch(userPage.value);
        schedulePreloadFill(() => listView.value?.$el, () => {
          if (userState.value === 'success' && !userHasFinished.value && !activeLoad)
            appendNextUserPage(true).catch(() => {});
        });
        return true;
      } else {
        userHasFinished.value = true;
        if (userPage.value === 0 && userState.value === 'loading') userState.value = 'empty';
        return false;
      }
    } catch (error) {
      if (token !== prefetcher.getToken()) return false;
      console.error('加载用户搜索结果失败:', error);
      if (!silent) {
        showShortToast(t('search.loadingUserFailed'));
        if (userPage.value === 0 && userState.value === 'loading')
          userState.value = 'failed';
        else
          userLoadMoreFailed.value = true;
      }
      throw error;
    } finally {
      if (activeLoad === promise) activeLoad = null;
      if (token === prefetcher.getToken()) userIsLoading.value = false;
    }
  })();
  activeLoad = promise;
  return promise;
}

// 加载更多用户数据
const loadMoreUserData = async ({ done }: any = { done: () => { } }) => {
  if (userHasFinished.value) {
    done('empty');
    return;
  }
  const token = prefetcher.getToken();
  try {
    const hasMore = await appendNextUserPage(false);
    if (token !== prefetcher.getToken()) return;
    done(hasMore ? 'ok' : 'empty');
  } catch {
    if (token !== prefetcher.getToken()) return;
    done('error');
  }
};

// 执行搜索（当 keyword 变化时）
const startSearch = () => {
  // 纯标签筛选没有关键词，用户搜索不适用
  if (!props.keyword) {
    if (userState.value === 'loading') userState.value = 'empty';
    return;
  }
  if (props.keyword && userState.value === 'loading') {
    console.log('用户组件开始搜索:', props.keyword);
    resetResult();
    loadMoreUserData();
  }
};

// 监听 keyword 变化，重新搜索
watch(() => props.keyword, (newKeyword) => {
  if (newKeyword && userState.value !== 'loading') {
    console.log('用户组件关键词变化，重新搜索:', newKeyword);
    resetResult();
    loadMoreUserData();
  }
});

defineExpose({
  startSearch
});

// 点击错误图片刷新数据
const handleErrorClick = () => {
  resetResult();
  loadMoreUserData();
};

// 滚动监听
function handleScroll(e: Event): void {
  const target = e.target as HTMLElement;
  scrollTop = target.scrollTop;
  if (userState.value === 'success' && !userHasFinished.value && !activeLoad && isNearScrollBottom(target))
    appendNextUserPage(true).catch(() => {});
}
// 回到此页面时恢复滚动位置
onActivated(() => {
  if (listView.value)
    listView.value.$el.scrollTop = scrollTop;
});
</script>

<template>
  <div v-if="userState === 'loading'" class="loading">
    <loadingHuawu>数据加载中</loadingHuawu>
  </div>
  <div v-else-if="userState === 'failed'" class="loading" @click="handleErrorClick">
    <errorHuawu>用户列表加载失败了喵~</errorHuawu>
  </div>
  <div v-else-if="userState === 'empty'" class="loading" @click="handleErrorClick">
    <errorHuawu>暂无用户内容</errorHuawu>
  </div>
  <v-infinite-scroll v-else color="#00796B" @load="loadMoreUserData" :disabled="userHasFinished" class="list-view"
    ref="listView" @scroll="handleScroll">
    <div class="list-container">
      <user-list-item v-for="(item, index) in userResult" :key="index" :item="{
        uid: item.uid,
        username: item.username,
        nickname: item.nickname,
        avatar: item.avatar,
        signature: '',
        videoNum: 0,
        imageNum: 0,
        followNum: 0,
        fansNum: 0,
        friendNum: 0,
        following: false,
        fansing: false,
        friending: false
      }" />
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
