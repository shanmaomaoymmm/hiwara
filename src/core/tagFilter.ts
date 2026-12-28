import { defineStore } from 'pinia';

/**
 * 临时标签筛选状态：包含标签交给服务器做 AND 过滤，排除标签在客户端按条目过滤。
 * 不写数据库，应用重启即清空。
 */

// 标签按接口返回的原样值比较（小写 + 下划线），这里只去空格和重复
function normalizeTags(tags: string[]): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const raw of tags) {
    const tag = raw.trim();
    if (!tag || seen.has(tag)) continue;
    seen.add(tag);
    result.push(tag);
  }
  return result;
}

export const tagFilter = defineStore('tagFilter', {
  state: () => ({
    include: [] as string[],
    exclude: [] as string[],
  }),
  getters: {
    active: (state) => state.include.length > 0 || state.exclude.length > 0,
  },
  actions: {
    setInclude(tags: string[]) {
      this.include = normalizeTags(tags);
    },
    setExclude(tags: string[]) {
      this.exclude = normalizeTags(tags);
    },
    reset() {
      this.include = [];
      this.exclude = [];
    },
  },
});

/**
 * 从接口返回的 tags 里取标签 id。
 * 不同接口形状不一致：列表接口给对象数组（{id, ...}），搜索接口给字符串数组。
 */
export function tagIds(tags: unknown): string[] {
  if (!Array.isArray(tags)) return [];
  return tags
    .map((tag) => {
      if (typeof tag === 'string') return tag;
      if (tag && typeof tag === 'object' && 'id' in tag) {
        const id = (tag as { id?: unknown }).id;
        return typeof id === 'string' ? id : '';
      }
      return '';
    })
    .filter((tag) => tag.length > 0);
}

/**
 * 条目是否应显示：命中任一排除标签即隐藏；包含标签必须全部命中。
 * 服务端已按包含标签过滤过的列表重复校验一次也无副作用。
 */
export function matchesTagFilter(
  tags: string[] | undefined,
  include: string[],
  exclude: string[]
): boolean {
  const values = tags ?? [];
  if (exclude.length > 0 && values.some((tag) => exclude.includes(tag))) return false;
  if (include.length > 0 && !include.every((tag) => values.includes(tag))) return false;
  return true;
}

/**
 * 当前标签筛选状态签名，用于跨页面/Tab 判断筛选是否发生变化。
 */
export function tagFilterSignature(include: string[], exclude: string[]): string {
  return `${include.join(',')}|${exclude.join(',')}`;
}

/**
 * 判断错误是否为标签参数无效（HTTP 400 / 404），避免把断网、超时、5xx 误报为标签拼写错误。
 */
export function isTagInvalidError(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error ?? '');
  return /\b(400|404)\b/.test(message);
}
