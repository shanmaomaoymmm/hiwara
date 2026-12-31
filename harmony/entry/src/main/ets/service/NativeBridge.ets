import { invoke as rustInvoke, setDataDir, takeEvents } from 'libhiwara_native.so';
import { window } from '@kit.ArkUI';
import { DebugConfig } from './DebugConfig';

interface InvokeEnvelope {
  cmd: string;
  args: Record<string, Object>;
}

interface PendingResult {
  done: boolean;
  data?: Object | null;
  error?: string;
}

interface AsyncKeyResult {
  __asyncKey: string;
}

interface NotDoneResult {
  done: boolean;
}

interface FailedResult {
  done: boolean;
  error: string;
}

interface PollDataResult {
  done: boolean;
  data: Object | null;
}

interface OkEnvelope {
  ok: boolean;
  data: Object | null;
  error?: string;
}

interface ErrorEnvelope {
  ok: boolean;
  error: string;
}

interface DebugInfo {
  buildMode: string;
  webDebugging: boolean;
  dataDir: string;
  commands: number;
  errors: number;
  events: number;
  pending: number;
}

/**
 * 注入到 ArkWeb 的 JSProxy 对象。
 * 业务命令经 NAPI 直接进入 hiwara-core；Rust 事件由定时泵回 WebView。
 */
export class NativeBridge {
  private emitEvent: (event: string, payload: string) => void;
  private results: Map<string, PendingResult> = new Map<string, PendingResult>();
  private seq: number = 0;
  private pumpTimer: number = -1;
  private commandCount: number = 0;
  private errorCount: number = 0;
  private eventCount: number = 0;
  private dataDir: string;

  constructor(dataDir: string, emitEvent: (event: string, payload: string) => void) {
    this.dataDir = dataDir;
    this.emitEvent = emitEvent;
    setDataDir(dataDir);
    this.pumpTimer = setInterval(() => {
      this.pumpEvents();
    }, 120);
  }

  invoke(payload: string): string {
    let envelope: InvokeEnvelope;
    try {
      envelope = JSON.parse(payload) as InvokeEnvelope;
    } catch (e) {
      return this.okError('桥接参数不是合法 JSON');
    }

    const cmd: string = envelope.cmd ?? '';
    const args: Record<string, Object> = envelope.args ?? {};
    this.commandCount++;
    DebugConfig.log(`invoke ${cmd}`);

    if (cmd === 'poll_result') {
      return this.pollResult(String(args['key'] ?? ''));
    }

    // 窗口操作必须同步执行，保证 startMoving 赶上 pointerdown 当刻。
    if (cmd === 'window_minimize' || cmd === 'window_toggle_maximize' ||
        cmd === 'window_start_move' || cmd === 'window_is_maximized') {
      const mainWindow: window.Window | undefined = AppStorage.get<window.Window>('harmonyWindow');
      if (mainWindow === undefined) return this.ok(false);
      try {
        if (cmd === 'window_minimize') {
          mainWindow.minimize();
          return this.ok(undefined);
        }
        if (cmd === 'window_start_move') {
          mainWindow.startMoving();
          return this.ok(undefined);
        }
        const maximized: boolean = mainWindow.getWindowStatus() === window.WindowStatusType.MAXIMIZE;
        if (cmd === 'window_toggle_maximize') {
          if (maximized) mainWindow.recover();
          else mainWindow.maximize();
          return this.ok(undefined);
        }
        return this.ok(maximized);
      } catch (e) {
        this.errorCount++;
        DebugConfig.warn(`窗口命令 ${cmd} 失败: ${String(e)}`);
        return this.ok(false);
      }
    }

    if (cmd === 'shutdown_app') {
      this.emitEvent('close-requested', '{}');
      return this.ok(undefined);
    }

    const key: string = 'r' + (++this.seq);
    this.results.set(key, { done: false });
    try {
      const json: string = rustInvoke(cmd, JSON.stringify(args));
      const parsed: OkEnvelope = JSON.parse(json) as OkEnvelope;
      if (parsed.ok) {
        this.results.set(key, { done: true, data: parsed.data });
      } else {
        this.errorCount++;
        this.results.set(key, { done: true, error: String(parsed.error ?? 'Rust 命令失败') });
      }
    } catch (e) {
      this.errorCount++;
      DebugConfig.warn(`${cmd} 失败: ${String(e)}`);
      this.results.set(key, { done: true, error: String(e) });
    }

    const asyncKey: AsyncKeyResult = { __asyncKey: key };
    return this.ok(asyncKey);
  }

  invokeAsync(payload: string): Promise<string> {
    return Promise.resolve(this.invoke(payload));
  }

  private pollResult(key: string): string {
    const result: PendingResult | undefined = this.results.get(key);
    if (!result || !result.done) {
      const pending: NotDoneResult = { done: false };
      return this.ok(pending);
    }
    this.results.delete(key);
    if (result.error !== undefined) {
      const failed: FailedResult = { done: true, error: result.error };
      return this.ok(failed);
    }
    const finished: PollDataResult = { done: true, data: result.data ?? null };
    return this.ok(finished);
  }

  private pumpEvents(): void {
    let events: string[];
    try {
      events = takeEvents();
    } catch (e) {
      return;
    }
    for (const raw of events) {
      this.eventCount++;
      try {
        const item = JSON.parse(raw) as Record<string, Object>;
        const event: string = String(item['event'] ?? '');
        const payload: Object = item['payload'] ?? new Map<string, Object>();
        if (event.length > 0) this.emitEvent(event, JSON.stringify(payload));
      } catch (e) {
        // 单条事件解析失败不影响后续事件
      }
    }
  }

  /** 供调试面板展示；只汇总计数与路径，不打印 Cookie / 鉴权参数。 */
  debugInfo(): string {
    const info: DebugInfo = {
      buildMode: DebugConfig.buildMode,
      webDebugging: DebugConfig.webDebugging,
      dataDir: this.dataDir,
      commands: this.commandCount,
      errors: this.errorCount,
      events: this.eventCount,
      pending: this.results.size,
    };
    return JSON.stringify(info);
  }

  private ok(data?: Object | null): string {
    const envelope: OkEnvelope = { ok: true, data: data ?? null };
    return JSON.stringify(envelope);
  }

  private okError(message: string): string {
    const envelope: ErrorEnvelope = { ok: false, error: message };
    return JSON.stringify(envelope);
  }
}
