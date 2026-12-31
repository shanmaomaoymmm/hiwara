#!/usr/bin/env node
/**
 * WebView 网络请求调试记录器
 *
 * 用法（项目根目录）：
 *   node scripts/cdp-network-logger.mjs           # 自动带调试端口启动 npx tauri dev 并开始记录
 *   node scripts/cdp-network-logger.mjs --attach  # 应用已自行带 9222 端口启动时，只连接记录
 *
 * 按 Ctrl+C 结束并生成汇总报告。
 * 输出目录：.workbuddy/network-log/
 *   - session-*.jsonl   每条请求的完整记录
 *   - latest-report.txt 分类汇总与外部直连明细
 *
 * 判定口径：
 *   [IPC   ] ipc.localhost                      -> Tauri 本地命令通道（请求 Rust 层执行）
 *   [RELAY ] 127.0.0.1:<网关>/relay?url=...     -> WebView 请求本地 Rust 网关（由 Rust 访服务器）
 *   [LOCAL ] localhost / tauri.localhost / blob / data 等 -> 应用自身资源
 *   [EXTERN] 其他 http(s) 主机                  -> WebView 直连外部服务器（需要排查）
 *
 * 注意：内嵌外站子 WebView 的流量经 proxy_url 指向 Rust 网关，CDP 看到的目标是
 * 127.0.0.1:<网关>，网关内部再访问真实站点；因此 CDP 用于确认「WebView 有没有绕过 Rust」。
 */

import http from 'node:http';
import net from 'node:net';
import fs from 'node:fs';
import path from 'node:path';
import { spawn, execFileSync } from 'node:child_process';

const PORT = Number(process.env.CDP_PORT || 9222);
const ATTACH = process.argv.includes('--attach');
const ROOT = path.resolve(import.meta.dirname, '..');
const LOG_DIR = path.join(ROOT, '.workbuddy', 'network-log');
fs.mkdirSync(LOG_DIR, { recursive: true });

const stamp = new Date().toISOString().replace(/[:.]/g, '-');
const RAW_PATH = path.join(LOG_DIR, `session-${stamp}.jsonl`);
const REPORT_PATH = path.join(LOG_DIR, 'latest-report.txt');
const rawStream = fs.createWriteStream(RAW_PATH, { flags: 'a' });

const records = new Map(); // key: `${wsKey}#${requestId}`
const sessions = new Map(); // wsKey -> { ws, target, closed }
let child = null;
let shuttingDown = false;

function log(...args) {
  console.log(...args);
}

function fetchJson(url, timeout = 1500) {
  return new Promise((resolve, reject) => {
    const req = http.get(url, { timeout }, (res) => {
      let body = '';
      res.setEncoding('utf8');
      res.on('data', (c) => (body += c));
      res.on('end', () => {
        try {
          resolve(JSON.parse(body));
        } catch (e) {
          reject(e);
        }
      });
    });
    req.on('timeout', () => req.destroy(new Error('timeout')));
    req.on('error', reject);
  });
}

const LOCAL_HOSTS = new Set(['localhost', '127.0.0.1', '[::1]', '::1', 'tauri.localhost', '0.0.0.0']);

function classify(url) {
  if (!/^https?:\/\//i.test(url)) return { kind: 'LOCAL', host: '', relayTarget: '' };
  let u;
  try {
    u = new URL(url);
  } catch {
    return { kind: 'LOCAL', host: '', relayTarget: '' };
  }
  const host = u.host.toLowerCase();
  const hostname = u.hostname.toLowerCase();
  if (hostname === 'ipc.localhost') return { kind: 'IPC', host, relayTarget: '' };
  if (u.pathname === '/relay' && LOCAL_HOSTS.has(hostname)) {
    return { kind: 'RELAY', host, relayTarget: u.searchParams.get('url') || '' };
  }
  if (LOCAL_HOSTS.has(hostname) || hostname.endsWith('.localhost')) {
    return { kind: 'LOCAL', host, relayTarget: '' };
  }
  return { kind: 'EXTERN', host, relayTarget: '' };
}

const KEEP_HEADERS = new Set(['referer', 'user-agent', 'range', 'if-range', 'origin', 'x-site', 'authorization', 'content-type']);

function pickHeaders(headers = {}) {
  const out = {};
  for (const [k, v] of Object.entries(headers)) {
    if (KEEP_HEADERS.has(k.toLowerCase())) out[k] = typeof v === 'string' ? v : String(v);
  }
  return out;
}

function keyOf(wsKey, requestId) {
  return `${wsKey}#${requestId}`;
}

function upsert(wsKey, target, id, patch) {
  const key = keyOf(wsKey, id);
  let rec = records.get(key);
  if (!rec) {
    rec = {
      ts: new Date().toISOString(),
      targetTitle: target?.title || '',
      targetUrl: target?.url || '',
      requestId: id,
      url: '',
      method: '',
      resourceType: '',
      initiator: '',
      headers: {},
      ...patch
    };
    records.set(key, rec);
  } else {
    Object.assign(rec, patch);
  }
  return rec;
}

function onEvent(wsKey, target, msg) {
  const p = msg.params || {};
  if (msg.method === 'Network.requestWillBeSent') {
    const req = p.request || {};
    const rec = upsert(wsKey, target, p.requestId, {
      url: req.url || '',
      method: req.method || '',
      resourceType: p.type || '',
      initiator: p.initiator?.type || '',
      headers: pickHeaders(req.headers),
      frameId: p.frameId || '',
      loaderId: p.loaderId || '',
      wallTime: p.wallTime ?? null
    });
    const c = classify(rec.url);
    rec.kind = c.kind;
    rec.host = c.host;
    rec.relayTarget = c.relayTarget;
    rawStream.write(JSON.stringify(rec) + '\n');
    if (c.kind === 'EXTERN') {
      log(`[EXTERN] ${rec.method} ${rec.resourceType || '?'} ${rec.url}`);
      if (Object.keys(rec.headers).length) log(`         headers: ${JSON.stringify(rec.headers)}`);
    } else if (c.kind === 'RELAY') {
      log(`[RELAY ] ${rec.method} ${rec.resourceType || '?'} ${c.relayTarget}`);
    }
  } else if (msg.method === 'Network.responseReceived') {
    const res = p.response || {};
    upsert(wsKey, target, p.requestId, {
      status: res.status ?? null,
      mimeType: res.mimeType || '',
      fromDiskCache: !!res.fromDiskCache,
      fromServiceWorker: !!res.fromServiceWorker,
      responseUrl: res.url || ''
    });
  } else if (msg.method === 'Network.loadingFailed') {
    upsert(wsKey, target, p.requestId, {
      failed: true,
      errorText: p.errorText || '',
      canceled: !!p.canceled
    });
  } else if (msg.method === 'Network.webSocketCreated') {
    const rec = {
      ts: new Date().toISOString(),
      kind: classify(p.url).kind,
      host: classify(p.url).host,
      method: 'WS',
      resourceType: 'WebSocket',
      url: p.url || '',
      targetTitle: target?.title || '',
      targetUrl: target?.url || ''
    };
    rawStream.write(JSON.stringify(rec) + '\n');
    if (rec.kind === 'EXTERN') log(`[EXTERN] WebSocket ${p.url}`);
  }
}

function attachTarget(target, wsKey) {
  if (shuttingDown || sessions.has(wsKey)) return;
  let ws;
  try {
    ws = new WebSocket(target.webSocketDebuggerUrl);
  } catch (e) {
    return;
  }
  sessions.set(wsKey, { ws, target, closed: false });
  let nextId = 1;
  const send = (method, params = {}) => {
    if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ id: nextId++, method, params }));
  };
  ws.addEventListener('open', () => {
    log(`[ATTACH] ${target.title || '(无标题)'}  ${target.url || '(about:blank)'}`);
    send('Network.enable');
    send('Page.enable');
  });
  ws.addEventListener('message', (ev) => {
    let msg;
    try {
      msg = JSON.parse(ev.data);
    } catch {
      return;
    }
    if (msg.method) onEvent(wsKey, target, msg);
  });
  ws.addEventListener('close', () => {
    const s = sessions.get(wsKey);
    if (s) s.closed = true;
    sessions.delete(wsKey);
  });
  ws.addEventListener('error', () => {
    sessions.delete(wsKey);
  });
}

async function pollTargets() {
  if (shuttingDown) return;
  try {
    const list = await fetchJson(`http://127.0.0.1:${PORT}/json/list`);
    const alive = new Set();
    for (const t of list) {
      if (t.type !== 'page' || !t.webSocketDebuggerUrl) continue;
      const key = t.webSocketDebuggerUrl;
      alive.add(key);
      const s = sessions.get(key);
      if (!s) attachTarget(t, key);
      else s.target = t;
    }
    for (const [key, s] of sessions) {
      if (!alive.has(key)) {
        try { s.ws.close(); } catch {}
        sessions.delete(key);
      }
    }
  } catch {
    // 应用尚未就绪，继续轮询
  }
}

function writeReport() {
  const all = [...records.values()];
  const byKind = { EXTERN: [], RELAY: [], LOCAL: [], IPC: [] };
  const hostCounts = new Map();
  const ipcCommands = new Map();
  for (const r of all) {
    (byKind[r.kind] || byKind.LOCAL).push(r);
    if (r.kind === 'EXTERN') hostCounts.set(r.host, (hostCounts.get(r.host) || 0) + 1);
    if (r.kind === 'IPC') {
      let cmd = '';
      try { cmd = decodeURIComponent(new URL(r.url).pathname.replace(/^\//, '')); } catch {}
      if (cmd) ipcCommands.set(cmd, (ipcCommands.get(cmd) || 0) + 1);
    }
  }
  byKind.EXTERN.sort((a, b) => a.ts.localeCompare(b.ts));
  byKind.RELAY.sort((a, b) => a.ts.localeCompare(b.ts));

  const lines = [];
  lines.push(`WebView 网络请求调试报告  ${new Date().toLocaleString('zh-CN')}`);
  lines.push(`原始日志: ${RAW_PATH}`);
  lines.push(`总请求数: ${all.length}`);
  lines.push(`  IPC   (Tauri 本地命令通道) : ${byKind.IPC.length}`);
  lines.push(`  LOCAL (本地自身资源)       : ${byKind.LOCAL.length}`);
  lines.push(`  RELAY (经 Rust 网关转发)   : ${byKind.RELAY.length}`);
  lines.push(`  EXTERN (WebView 直连外部)  : ${byKind.EXTERN.length}`);
  lines.push('');
  if (ipcCommands.size) {
    lines.push('Rust 命令调用统计（来自 ipc.localhost）:');
    for (const [c, n] of [...ipcCommands.entries()].sort((a, b) => b[1] - a[1])) {
      lines.push(`  ${c}: ${n}`);
    }
    lines.push('');
  }
  if (hostCounts.size) {
    lines.push('外部直连主机统计:');
    for (const [h, n] of [...hostCounts.entries()].sort((a, b) => b[1] - a[1])) {
      lines.push(`  ${h}: ${n}`);
    }
    lines.push('');
  }
  lines.push('=== EXTERN 明细（WebView 直连外部服务器）===');
  if (!byKind.EXTERN.length) lines.push('  （无）');
  for (const r of byKind.EXTERN) {
    lines.push(`  ${r.ts}  ${r.method} ${r.resourceType} ${r.url}`);
    if (r.status != null) lines.push(`      status=${r.status} mime=${r.mimeType || ''} cache=${r.fromDiskCache}`);
    if (r.failed) lines.push(`      failed=${r.errorText}`);
    if (Object.keys(r.headers || {}).length) lines.push(`      headers=${JSON.stringify(r.headers)}`);
    lines.push(`      target=${r.targetTitle || r.targetUrl}`);
  }
  lines.push('');
  lines.push('=== RELAY 明细（WebView -> 本地 Rust 网关 -> 真实目标）===');
  const relayTargets = new Set(byKind.RELAY.map((r) => r.relayTarget).filter(Boolean));
  for (const t of relayTargets) lines.push(`  ${t}`);
  if (!relayTargets.size) lines.push('  （无）');

  fs.writeFileSync(REPORT_PATH, lines.join('\n') + '\n', 'utf8');
  log('');
  log(`报告已写入: ${REPORT_PATH}`);
  log(`原始日志:   ${RAW_PATH}`);
  log(`汇总: IPC=${byKind.IPC.length}  LOCAL=${byKind.LOCAL.length}  RELAY=${byKind.RELAY.length}  EXTERN=${byKind.EXTERN.length}`);
}

async function shutdown() {
  if (shuttingDown) return;
  shuttingDown = true;
  for (const s of sessions.values()) {
    try { s.ws.close(); } catch {}
  }
  sessions.clear();
  if (child && child.pid) {
    try {
      if (process.platform === 'win32') {
        execFileSync('taskkill', ['/pid', String(child.pid), '/t', '/f'], { stdio: 'ignore' });
      } else {
        process.kill(-child.pid, 'SIGTERM');
      }
    } catch {}
  }
  rawStream.end(() => {
    writeReport();
    process.exit(0);
  });
  setTimeout(() => process.exit(0), 2000).unref();
}

process.on('SIGINT', shutdown);
process.on('SIGTERM', shutdown);

log('=== WebView 网络请求记录器已启动 ===');
log(`CDP 端口: ${PORT}`);
log(`原始日志: ${RAW_PATH}`);
log('请在应用窗口中正常操作（登录、浏览、播放、打开内嵌网页等）；出现 [EXTERN] 即为 WebView 直连外部。');
log('完成后按 Ctrl+C 生成汇总报告。');

function portInUse(port, host = '127.0.0.1') {
  return new Promise((resolve) => {
    const s = net.createConnection({ port, host });
    s.setTimeout(400);
    s.on('connect', () => { s.destroy(); resolve(true); });
    s.on('error', () => resolve(false));
    s.on('timeout', () => { s.destroy(); resolve(false); });
  });
}

if (!ATTACH && (await portInUse(1420, '127.0.0.1') || await portInUse(1420, '::1'))) {
  log('检测到 1420 端口已有 dev 服务在运行，自动切换为仅记录模式（--attach）。');
} else if (!ATTACH) {
  const env = { ...process.env };
  const extra = env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS || '';
  env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = extra.includes('--remote-debugging-port=')
    ? extra
    : `${extra} --remote-debugging-port=${PORT}`.trim();
  log('正在启动 npx tauri dev ...');
  child = process.platform === 'win32'
    ? spawn('cmd.exe', ['/d', '/s', '/c', 'npx tauri dev'], {
        cwd: ROOT, env, stdio: ['ignore', 'inherit', 'inherit'], windowsHide: false
      })
    : spawn('npx', ['tauri', 'dev'], {
        cwd: ROOT, env, stdio: ['ignore', 'inherit', 'inherit'], detached: true
      });
  child.on('exit', (code) => {
    if (!shuttingDown) {
      log(`tauri dev 已退出 (code=${code})`);
      shutdown();
    }
  });
}

const secondsArg = process.argv.find((a) => a.startsWith('--seconds='));
if (secondsArg) {
  const sec = Number(secondsArg.split('=')[1]);
  if (Number.isFinite(sec) && sec > 0) {
    log(`将在 ${sec} 秒后自动结束并生成报告。`);
    setTimeout(shutdown, sec * 1000).unref();
  }
}

const timer = setInterval(pollTargets, 400);
await pollTargets();
