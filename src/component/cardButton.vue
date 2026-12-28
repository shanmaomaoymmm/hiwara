<script setup lang="ts">
import notImg from '../static/img/not-img.jpg';
import lossImg from '../static/img/loss.png';
import iwaraSVG from '../assets/svg/iwara.svg'
import { computed, type PropType, ref, onMounted, onBeforeUnmount } from 'vue';
import { useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { ai } from '../core/store';
import { getImageIwara } from '../core/api';

const aiStore = ai();
const router = useRouter();
const { t, locale } = useI18n()

// 定义卡片数据接口
interface CardData {
  id?: string;
  title?: string;
  img?: string;
  author?: string;
  time?: string;
  viewNum?: number;
  likeNum?: number;
  longNum?: number;
  isR18?: boolean;
}

const props = defineProps({
  type: { type: String, default: 'video' },
  data: { type: Object as PropType<CardData>, required: true },
  isAI: { type: Boolean, default: undefined }, // 由父组件传入时覆盖 store 值
});

// 检测 CJK 语言（使用 10^4 进制大数单位）
const isCJK = computed(() => {
  const loc = locale.value
  return loc === 'zh-Hans' || loc === 'zh-Hant' || loc === 'ja' || loc === 'ko'
})

// 根据语言构建数字单位数组（CJK: 10^4 进制; 其他: 10^3 进制）
const numberUnits = computed(() => {
  const cjkThresholds = [1, 1e4, 1e8, 1e12, 1e16, 1e20, 1e24, 1e28, 1e32, 1e36, 1e40, 1e44, 1e48]
  const westernThresholds = [1, 1e3, 1e6, 1e9, 1e12, 1e15, 1e18, 1e21, 1e24, 1e27, 1e30, 1e33, 1e36]
  const thresholds = isCJK.value ? cjkThresholds : westernThresholds

  return thresholds.map((value, index) => ({
    value,
    name: index === 0 ? '' : t(`card.numberUnit${index}`)
  }))
})

// 最大支持的数值
const maxSupportedValue = computed(() => {
  const lastUnit = numberUnits.value[numberUnits.value.length - 1]
  return (isCJK.value ? 10000 : 1000) * lastUnit.value
})

// 直接显示阈值（小于该值不进行单位转换）
const directThreshold = computed(() => isCJK.value ? 10000 : 1000)

// 数字格式化函数 - 支持多语言大数单位
const formatNumber = (num: number): string => {
  if (isNaN(num)) return '0'

  const units = numberUnits.value
  const maxVal = maxSupportedValue.value
  const threshold = directThreshold.value

  // 小于阈值直接显示
  if (num < threshold) {
    return num.toString()
  }

  // 超过最大支持范围显示∞
  if (num > maxVal) {
    return '∞'
  }

  // 从最大的单位开始查找合适的单位
  for (let i = units.length - 1; i >= 0; i--) {
    const unit = units[i]
    if (num >= unit.value) {
      const result = num / unit.value
      // 优化小数显示：如果是整数或者小数部分为0，则不显示小数点
      if (result === Math.floor(result)) {
        return Math.floor(result) + unit.name
      } else {
        // 保留一位小数，但如果小数部分为0则显示整数
        const rounded = Math.round(result * 10) / 10
        if (rounded === Math.floor(rounded)) {
          return Math.floor(rounded) + unit.name
        } else {
          return rounded.toFixed(1) + unit.name
        }
      }
    }
  }

  // 默认返回原数字（理论上不会到达这里）
  return num.toString()
}

// 时间格式化函数 - 将秒数转换为 hh:mm:ss 或 mm:ss 格式
const formatTime = (seconds: number): string => {
  // 如果不能解析为有效数字，返回默认值
  if (isNaN(seconds) || seconds < 0) {
    return '00:00';
  }

  // 计算时、分、秒
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const secs = seconds % 60;

  // 根据是否存在小时来确定格式
  if (hours > 0) {
    // 显示为 hh:mm:ss 格式
    return `${hours.toString().padStart(2, '0')}:${minutes.toString().padStart(2, '0')}:${secs.toString().padStart(2, '0')}`;
  } else {
    // 显示为 mm:ss 格式
    return `${minutes.toString().padStart(2, '0')}:${secs.toString().padStart(2, '0')}`;
  }
};

// 时间显示格式化函数（多语言支持）
const formatTimeDisplay = (timeStr: string | undefined): string => {
  if (!timeStr) return ''

  const now = new Date()
  const date = new Date(timeStr)

  // 检查日期是否有效
  if (isNaN(date.getTime())) return ''

  const year = date.getFullYear()
  const month = (date.getMonth() + 1).toString().padStart(2, '0')
  const day = date.getDate().toString().padStart(2, '0')
  const dateStr = `${year}-${month}-${day}`
  const hours = date.getHours().toString().padStart(2, '0')
  const minutes = date.getMinutes().toString().padStart(2, '0')
  const timeFmt = `${hours}:${minutes}`

  // 获取当天零点的时间戳用于比较"今天"
  const todayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
  const dateStart = new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime()
  const diffDays = Math.floor((todayStart - dateStart) / (1000 * 60 * 60 * 24))

  // 非 CJK 语言：今天显示 HH:mm，其他显示 YYYY-MM-DD
  if (!isCJK.value) {
    if (diffDays === 0) {
      return timeFmt
    }
    return dateStr
  }

  // 计算时间差（毫秒）
  const diffMs = now.getTime() - date.getTime()
  const diffMinutes = Math.floor(diffMs / (1000 * 60))

  // 一小时内：X分钟前
  if (diffMinutes < 60) {
    const mins = diffMinutes < 0 ? 0 : diffMinutes
    if (mins <= 1) {
      return t('card.timeMinuteAgo', { n: mins })
    }
    return t('card.timeMinutesAgo', { n: mins })
  }

  // 今天：今天 HH:mm
  if (diffDays === 0) {
    return t('card.timeToday', { time: timeFmt })
  }

  // 昨天：昨天 HH:mm
  if (diffDays === 1) {
    return t('card.timeYesterday', { time: timeFmt })
  }

  // 2-3天前：N天前 HH:mm
  if (diffDays <= 3) {
    return t('card.timeDaysAgo', { n: diffDays, time: timeFmt })
  }

  // 再往前：YYYY-MM-DD
  return dateStr
};

// 计算属性用于格式化显示的数字
const formattedViewNum = computed(() => formatNumber(props.data.viewNum ?? 0));
const formattedLikeNum = computed(() => formatNumber(props.data.likeNum ?? 0));
// 根据type决定是否格式化longNum：视频类型显示为时间格式，图像类型使用大数格式
const formattedLongNum = computed(() => {
  if (props.type === 'video') {
    // 视频类型，格式化为时间格式
    return formatTime(props.data.longNum ?? 0);
  } else {
    // 图像类型，使用数字格式化
    return formatNumber(props.data.longNum ?? 0);
  }
});

// 格式化后的时间显示
const formattedTime = computed(() => formatTimeDisplay(props.data.time));

const cardRef = ref<HTMLElement | null>(null);
let observer: IntersectionObserver | null = null;
let enterTimer: ReturnType<typeof setTimeout> | null = null;
let imageLoadStarted = false;
let isUnmounted = false;

// 处理图片源，初始状态如果有图片链接则显示空字符串，等待 API 加载
const displayImg = ref(props.data.img && props.data.img !== 'file-loss'
  ? '' // 初始为空，等待 API 加载完成
  : (props.data.img === 'file-loss' ? lossImg : notImg));

function handleImageError() {
  if (displayImg.value !== notImg) {
    if (displayImg.value.startsWith('blob:')) URL.revokeObjectURL(displayImg.value);
    displayImg.value = notImg;
  }
}

function clearEnterTimer() {
  if (enterTimer !== null) {
    clearTimeout(enterTimer);
    enterTimer = null;
  }
}

async function loadCoverImage() {
  if (imageLoadStarted || !props.data.img || props.data.img === 'file-loss') return;
  imageLoadStarted = true;
  try {
    const resolvedIsAI = props.isAI !== undefined ? props.isAI : aiStore.value;
    const blobUrl = await getImageIwara(props.data.img, resolvedIsAI);
    if (isUnmounted) {
      if (blobUrl.startsWith('blob:')) URL.revokeObjectURL(blobUrl);
      return;
    }
    displayImg.value = blobUrl;
  } catch {
    if (!isUnmounted) displayImg.value = notImg;
  }
}

onMounted(() => {
  if (!props.data.img || props.data.img === 'file-loss') return;
  if (typeof IntersectionObserver !== 'undefined' && cardRef.value) {
    // 卡片在视口附近驻留满 140ms 后再入队加载，快速划过时直接取消定时器
    observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          if (imageLoadStarted || enterTimer !== null) return;
          enterTimer = setTimeout(() => {
            enterTimer = null;
            observer?.disconnect();
            observer = null;
            void loadCoverImage();
          }, 140);
        } else {
          clearEnterTimer();
        }
      },
      { rootMargin: '120px 0px' }
    );
    observer.observe(cardRef.value);
  } else {
    void loadCoverImage();
  }
});

onBeforeUnmount(() => {
  isUnmounted = true;
  clearEnterTimer();
  observer?.disconnect();
  observer = null;
  if (displayImg.value.startsWith('blob:')) URL.revokeObjectURL(displayImg.value);
});

async function clickCard() {
  // return
  if (!props.data.id) {
    console.error('缺少id');
    return;
  }
  const resolvedIsAI = props.isAI !== undefined ? props.isAI : aiStore.value;
  const queryIsAI = resolvedIsAI ? 'true' : 'false';
  if (props.type === 'video') {
    router.push({ path: `/player/${props.data.id}/${Math.random().toString(36).substring(2, 8)}`, query: { isAI: queryIsAI } });
  } else if (props.type === 'image') {
    router.push({ path: `/image/${props.data.id}`, query: { isAI: queryIsAI } });
  }
}
</script>

<template>
  <div ref="cardRef" class="card-button" v-ripple @click="clickCard">
    <div class="card-image">
      <div class="placeholder">
        <img :src="iwaraSVG" class="img" />
      </div>
      <img
        v-if="displayImg"
        :src="displayImg"
        class="cover-img"
        @error="handleImageError"
      />
      <div class="info1">
        <div></div>
        <div class="isR18">
          <span v-if="props.data.isR18">
            R-18
          </span>
        </div>
        <div class="viewNum">
          <span v-if="props.type === 'video'">
            <font-awesome-icon icon="fa-regular fa-circle-play" />{{ formattedViewNum }}
          </span>
          <span v-else-if="props.type === 'image'">
            <font-awesome-icon icon="fa-regular fa-eye" />{{ formattedViewNum }}
          </span>
          &nbsp;
          <span>
            <font-awesome-icon icon="fa-regular fa-heart" />{{ formattedLikeNum }}
          </span>
        </div>
        <div class="longNum">
          <span v-if="!(props.type === 'image' && props.data.longNum as number <= 1)">
            {{ formattedLongNum }}
          </span>
        </div>
      </div>
    </div>
    <div class="title">
      <div>{{ props.data.title }}</div>
    </div>
    <div class="info2">
      <div class="content">
        <div class="author">
          <font-awesome-icon icon="fa-regular fa-user" />{{ props.data.author }}
        </div>
        <div class="time">
          {{ formattedTime }}
        </div>
      </div>
    </div>
  </div>
</template>

<style lang="scss" scoped>
.card-button {
  position: relative;
  height: 180px;
  width: 100%;
  overflow: hidden;
  display: flex;
  flex-direction: column;
  background-color: var(--color-bg-card);
  box-shadow: var(--shadow-card);
  border-radius: 4px;
  cursor: pointer;
  user-select: none;
}

.card-image {
  // aspect-ratio: 16 / 10;
  position: relative;
  flex: 1;
  min-height: 0;
  overflow: hidden;
  cursor: pointer;
  user-select: none;
}

.cover-img {
  position: absolute;
  inset: 0;
  z-index: 1;
  width: 100%;
  height: 100%;
  object-fit: cover;
  animation: cover-fade-in 0.2s ease;
}

@keyframes cover-fade-in {
  from {
    opacity: 0;
  }
  to {
    opacity: 1;
  }
}

.placeholder {
  position: absolute;
  inset: 0;
  z-index: 0;
  overflow: hidden;
  width: 100%;
  height: 100%;
  background-color: var(--color-bg-placeholder);
  display: flex;
  justify-content: center;
  align-items: center;

  .img {
    width: 60px;
  }
}

.info1 {
  position: relative;
  z-index: 2;
  width: 100%;
  height: 100%;
  display: grid;
  grid-template-columns: repeat(2, 1fr);


  .isR18 {
    display: flex;
    justify-content: flex-end;
    align-items: start;
    padding: 6px;

    span {
      display: inline-block;
      background: var(--color-badge);
      text-shadow: var(--shadow-badge-text);
      font-size: 0.6rem;
      font-weight: 500;
      padding: 1px 4px;
      color: var(--color-text-on-dark);
      font-family: sans-serif;
    }
  }

  .viewNum {
    display: flex;
    justify-content: flex-start;
    align-items: end;
    padding: 6px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;

    span {
      display: inline-block;
      font-size: 0.7rem;
      color: var(--color-text-on-image);
      text-shadow: var(--shadow-image-text);

      svg {
        filter: var(--shadow-icon);
      }
    }
  }

  .longNum {
    display: flex;
    justify-content: flex-end;
    align-items: end;
    padding: 6px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;

    span {
      display: inline-block;
      font-size: 0.7rem;
      color: var(--color-text-on-image);
      text-shadow: var(--shadow-image-text);
    }
  }
}

.title {
  font-size: 1rem;
  height: 2rem;
  overflow: hidden;

  padding: 0 10px;
  display: flex;
  align-items: center;
  justify-self: start;
  color: var(--color-text-primary);

  div {
    text-overflow: ellipsis;
    white-space: nowrap;
    overflow: hidden;
  }
}

.info2 {
  padding: 0 10px;
  font-size: 0.8rem;
  height: 2rem;
  display: flex;
  align-items: center;
  justify-self: start;

  .content {
    width: 100%;
    display: grid;
    grid-template-columns: repeat(2, 50%);

    div {
      color: var(--color-text-muted);
      font-size: 0.8rem;
      text-overflow: ellipsis;
      white-space: nowrap;
      overflow: hidden;
    }

    div:nth-child(2) {
      text-align: right;
    }
  }
}
</style>