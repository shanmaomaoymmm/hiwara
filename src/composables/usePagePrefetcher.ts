import { nextTick } from 'vue';
import { getActivePinia } from 'pinia';
import { setupStore } from '../core/store';

export const DEFAULT_PRELOAD_SCREENS = 2;
export const MAX_PRELOAD_SCREENS = 5;

/**
 * 读取用户配置的列表预加载屏数（0 表示关闭提前预加载，默认 2 屏）。
 */
export function getPreloadScreens(): number {
  if (!getActivePinia()) return DEFAULT_PRELOAD_SCREENS;
  const val = setupStore().preloadScreens;
  return Number.isFinite(val) ? Math.min(MAX_PRELOAD_SCREENS, Math.max(0, val)) : DEFAULT_PRELOAD_SCREENS;
}

/**
 * 判断滚动容器是否接近底部（剩余可滚距离 <= 当前视口高度 * thresholdRatio）。
 * 默认按用户配置的预加载屏数动态计算，不同尺寸屏幕下都能维持对应屏数的余量。
 */
export function isNearScrollBottom(el: HTMLElement | null | undefined, thresholdRatio?: number): boolean {
  const ratio = thresholdRatio ?? getPreloadScreens();
  if (!el || ratio <= 0 || el.clientHeight <= 0) return false;
  const remaining = el.scrollHeight - el.scrollTop - el.clientHeight;
  return remaining <= el.clientHeight * ratio;
}

/**
 * 列表追加渲染完成后检查下方余量是否不足目标预加载屏数，不足时自动触发续载。
 */
export function schedulePreloadFill(
  getEl: () => HTMLElement | null | undefined,
  onNeedMore: () => void
): void {
  if (getPreloadScreens() <= 0) return;
  nextTick(() => {
    if (isNearScrollBottom(getEl())) onNeedMore();
  });
}

export interface PagePrefetcher<T> {
  loadPage: (page: number) => Promise<T[] | null>;
  prefetch: (page: number) => void;
  reset: () => void;
  getToken: () => number;
}

/**
 * 单页后台预取器：
 * - 消费当前页时优先复用已缓冲结果或在途预取请求，避免重复发请求
 * - 后台预取失败时静默吞错，等真正滚动加载到该页时再重新请求并反馈错误
 * - reset() 递增代际号并清空缓冲，自动丢弃刷新/换词前的过期响应
 */
export function createPagePrefetcher<T>(
  fetcher: (page: number) => Promise<T[]>
): PagePrefetcher<T> {
  let token = 0;
  let buffered: { page: number; token: number; items: T[] } | null = null;
  let inFlight: { page: number; token: number; promise: Promise<T[]> } | null = null;

  function startFetch(page: number, reqToken: number): Promise<T[]> {
    const promise = fetcher(page).then(
      (items) => {
        if (inFlight?.promise === promise) inFlight = null;
        return items;
      },
      (error) => {
        if (inFlight?.promise === promise) inFlight = null;
        throw error;
      }
    );
    inFlight = { page, token: reqToken, promise };
    return promise;
  }

  async function loadPage(page: number): Promise<T[] | null> {
    const reqToken = token;
    if (buffered && buffered.token === reqToken && buffered.page === page) {
      const items = buffered.items;
      buffered = null;
      return items;
    }

    const promise =
      inFlight && inFlight.token === reqToken && inFlight.page === page
        ? inFlight.promise
        : startFetch(page, reqToken);

    const items = await promise;
    if (reqToken !== token) return null;
    if (buffered && buffered.token === reqToken && buffered.page === page) buffered = null;
    return items;
  }

  function prefetch(page: number): void {
    if (getPreloadScreens() <= 0) return;
    const reqToken = token;
    if (buffered && buffered.token === reqToken && buffered.page === page) return;
    if (inFlight && inFlight.token === reqToken && inFlight.page === page) return;

    const promise = startFetch(page, reqToken);
    promise.then(
      (items) => {
        if (reqToken === token) buffered = { page, token: reqToken, items };
      },
      () => {
        // 后台预取失败静默忽略，待实际滚动到该页时再正常请求与报错
      }
    );
  }

  function reset(): void {
    token++;
    buffered = null;
    inFlight = null;
  }

  return {
    loadPage,
    prefetch,
    reset,
    getToken: () => token,
  };
}
