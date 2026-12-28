import { showShortToast } from '../toast';

export const DEFAULT_IMAGE_CONCURRENCY_MIN = 3;
export const DEFAULT_IMAGE_CONCURRENCY_MAX = 12;

const HARD_CONCURRENCY_MIN = 1;
const HARD_CONCURRENCY_MAX = 24;
const FAST_SUCCESS_MS = 2000;
const FAST_SUCCESSES_PER_STEP = 24;
const MAX_RATE_LIMIT_RETRIES = 4;
const RATE_LIMIT_NOTIFY_INTERVAL_MS = 10000;
const RATE_LIMIT_HOLD_MS = 30000;
const POST_RATE_LIMIT_DISPATCH_GAP_MS = 80;

export class ImageRateLimitError extends Error {
  retryAfterMs?: number;
  headers?: Record<string, string>;

  constructor(retryAfterMs?: number, headers?: Record<string, string>) {
    super('Request failed with status 429');
    this.name = 'ImageRateLimitError';
    this.retryAfterMs = retryAfterMs;
    this.headers = headers;
  }
}

export function parseRetryAfterMs(headers: Record<string, string> | undefined): number | undefined {
  if (!headers) return undefined;
  const raw = headers['retry-after'] || headers['Retry-After'];
  if (!raw) return undefined;
  const seconds = Number(raw);
  if (Number.isFinite(seconds) && seconds > 0)
    return Math.min(15000, Math.max(1000, Math.ceil(seconds * 1000)));
  const dateMs = Date.parse(raw);
  if (Number.isFinite(dateMs)) {
    const diff = dateMs - Date.now();
    if (diff > 0) return Math.min(15000, Math.max(1000, diff));
  }
  return undefined;
}

function isNonRetryableError(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error ?? '');
  return /\b(400|401|403|404|410)\b/.test(message);
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

// 封面图自适应并发调度器（AIMD + 全局 429 冷却 + LIFO 队列）
export class ImageLoadScheduler {
  private minLimit: number;
  private maxLimit: number;
  private currentLimit: number;
  private consecutiveFastSuccesses = 0;
  private consecutiveRateLimits = 0;
  private activeCount = 0;
  private cooldownUntil = 0;
  private rateLimitHoldUntil = 0;
  private nextDispatchAt = 0;
  private cooldownTimer: ReturnType<typeof setTimeout> | null = null;
  private lastNotifyAt = 0;
  private readonly queue: Array<() => void> = [];

  constructor(
    minLimit: number = DEFAULT_IMAGE_CONCURRENCY_MIN,
    maxLimit: number = DEFAULT_IMAGE_CONCURRENCY_MAX,
    initialLimit: number = 8
  ) {
    this.minLimit = minLimit;
    this.maxLimit = maxLimit;
    this.currentLimit = Math.min(maxLimit, Math.max(minLimit, initialLimit));
  }

  setBounds(min: number, max: number): void {
    const safeMin = Math.min(HARD_CONCURRENCY_MAX, Math.max(HARD_CONCURRENCY_MIN, Math.round(min)));
    const safeMax = Math.min(HARD_CONCURRENCY_MAX, Math.max(safeMin, Math.round(max)));
    this.minLimit = safeMin;
    this.maxLimit = safeMax;
    if (this.currentLimit < this.minLimit) {
      this.currentLimit = this.minLimit;
      this.drain();
    } else if (this.currentLimit > this.maxLimit) {
      this.currentLimit = this.maxLimit;
    }
  }

  async run<T>(url: string, fetcher: () => Promise<T>, maxRetries: number = 2): Promise<T> {
    let lastError: unknown;
    let normalAttempts = 0;
    let rateLimitAttempts = 0;

    while (true) {
      try {
        return await this.enqueue(async () => {
          const startedAt = Date.now();
          const result = await fetcher();
          this.recordSuccess(Date.now() - startedAt);
          return result;
        });
      } catch (error) {
        lastError = error;

        if (error instanceof ImageRateLimitError) {
          const cooldownMs = this.recordRateLimit(url, error.retryAfterMs, error.headers);
          rateLimitAttempts++;
          if (rateLimitAttempts > MAX_RATE_LIMIT_RETRIES) break;
          const jitterMs = 100 + Math.floor(Math.random() * 350);
          await sleep(cooldownMs + jitterMs);
          continue;
        }

        if (!isNonRetryableError(error)) this.recordCongestion();
        normalAttempts++;
        if (normalAttempts > maxRetries || isNonRetryableError(error)) break;
        await sleep(500 * normalAttempts);
      }
    }

    console.error('GET image failed:', lastError);
    throw lastError;
  }

  private enqueue<T>(task: () => Promise<T>): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const start = () => {
        this.activeCount++;
        task()
          .then(resolve, reject)
          .finally(() => {
            this.activeCount--;
            this.drain();
          });
      };

      const now = Date.now();
      if (now >= this.cooldownUntil && now >= this.nextDispatchAt && this.activeCount < this.currentLimit) {
        if (now < this.rateLimitHoldUntil) this.nextDispatchAt = now + POST_RATE_LIMIT_DISPATCH_GAP_MS;
        start();
      } else {
        this.queue.push(start);
        this.scheduleDrain();
      }
    });
  }

  private scheduleDrain(): void {
    const targetAt = Math.max(this.cooldownUntil, this.nextDispatchAt);
    const remaining = targetAt - Date.now();
    if (remaining <= 0) return;
    if (this.cooldownTimer !== null) clearTimeout(this.cooldownTimer);
    this.cooldownTimer = setTimeout(() => {
      this.cooldownTimer = null;
      this.drain();
    }, remaining);
  }

  private drain(): void {
    const now = Date.now();
    if (now < this.cooldownUntil || now < this.nextDispatchAt) {
      this.scheduleDrain();
      return;
    }
    const inHold = now < this.rateLimitHoldUntil;
    while (this.activeCount < this.currentLimit && this.queue.length > 0) {
      // LIFO 优先消费最新进入视口的图片，避免当前屏干等较早入队的旧图
      const next = this.queue.pop();
      if (next) next();
      if (inHold) {
        // 限流恢复期内错峰派发，避免冷却结束瞬间齐发多路请求再次触发 Cloudflare 突发限流
        this.nextDispatchAt = Date.now() + POST_RATE_LIMIT_DISPATCH_GAP_MS;
        if (this.queue.length > 0) this.scheduleDrain();
        return;
      }
    }
  }

  private recordSuccess(elapsedMs: number): void {
    const now = Date.now();
    // 限流恢复期（30s）内保持低并发不再爬坡，避免锯齿式反复触发 429
    if (now < this.rateLimitHoldUntil) {
      this.consecutiveFastSuccesses = 0;
      return;
    }
    this.consecutiveRateLimits = 0;
    if (elapsedMs > FAST_SUCCESS_MS) {
      this.consecutiveFastSuccesses = 0;
      return;
    }
    this.consecutiveFastSuccesses++;
    if (this.consecutiveFastSuccesses >= FAST_SUCCESSES_PER_STEP) {
      this.consecutiveFastSuccesses = 0;
      if (this.currentLimit < this.maxLimit) {
        this.currentLimit = Math.min(this.maxLimit, this.currentLimit + 1);
        this.drain();
      }
    }
  }

  private recordCongestion(): void {
    this.consecutiveFastSuccesses = 0;
    this.currentLimit = Math.max(this.minLimit, Math.floor(this.currentLimit / 2));
  }

  private recordRateLimit(url: string, retryAfterMs?: number, headers?: Record<string, string>): number {
    this.consecutiveRateLimits++;
    this.recordCongestion();
    const fallbackMs = Math.min(10000, 2500 * Math.pow(1.6, Math.min(this.consecutiveRateLimits - 1, 3)));
    const cooldownMs = retryAfterMs ?? Math.round(fallbackMs);
    const now = Date.now();
    this.rateLimitHoldUntil = Math.max(this.rateLimitHoldUntil, now + RATE_LIMIT_HOLD_MS);
    const until = now + cooldownMs;
    if (until > this.cooldownUntil) {
      this.cooldownUntil = until;
      this.scheduleDrain();
    }
    const effectiveCooldownMs = Math.max(cooldownMs, this.cooldownUntil - now);
    if (now - this.lastNotifyAt >= RATE_LIMIT_NOTIFY_INTERVAL_MS) {
      this.lastNotifyAt = now;
      console.warn('[iwara] 429 触发限流:', {
        url,
        retryAfterMs,
        effectiveCooldownMs,
        concurrencyLimit: this.currentLimit,
        headers,
      });
      void showShortToast(`请求过快触发限流，约 ${Math.ceil(effectiveCooldownMs / 1000)} 秒后自动重试`);
    }
    return effectiveCooldownMs;
  }
}

export const imageScheduler = new ImageLoadScheduler();

export function setImageConcurrencyBounds(min: number, max: number): void {
  imageScheduler.setBounds(min, max);
}
