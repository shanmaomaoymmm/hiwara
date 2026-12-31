#!/usr/bin/env node
/**
 * 准备 Windows 通用版便携包所需的 WebView2 固定版本运行时。
 *
 * 用法:
 *   node scripts/lib/win-portable-deps.mjs --arch x64|x86|arm64 [--print-dir]
 *
 * --print-dir 时仅向 stdout 打印含 msedgewebview2.exe 的目录（日志走 stderr），
 * 供 package_app_windows.ps1 直接复制为便携包内与 exe 同级的 webview2/。
 * CAB 与解压结果缓存到 .deps-cache/；设置 HIWARA_DEPS_CACHE 可覆盖缓存目录。
 */
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const CACHE = process.env.HIWARA_DEPS_CACHE || path.join(ROOT, '.deps-cache');

// WebView2 固定版本运行时 CAB：便携版内置后不依赖系统常青版，也不需要联网引导安装。
const WEBVIEW2_CABS = {
  x64: {
    url: process.env.HIWARA_WEBVIEW2_X64_URL
      ?? 'https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/4fe269a2-de5a-488b-b6a0-9d9a42d641b8/Microsoft.WebView2.FixedVersionRuntime.158.0.4370.45.x64.cab',
    sha256: process.env.HIWARA_WEBVIEW2_X64_SHA256 ?? null,
  },
  x86: {
    url: process.env.HIWARA_WEBVIEW2_X86_URL
      ?? 'https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/7bf8ee1e-f135-489c-81a6-d1f540583f17/Microsoft.WebView2.FixedVersionRuntime.158.0.4370.45.x86.cab',
    sha256: process.env.HIWARA_WEBVIEW2_X86_SHA256 ?? null,
  },
  arm64: {
    url: process.env.HIWARA_WEBVIEW2_ARM64_URL
      ?? 'https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/c1261e7b-e4ea-4c30-b939-e7551d5996c1/Microsoft.WebView2.FixedVersionRuntime.158.0.4370.45.arm64.cab',
    sha256: process.env.HIWARA_WEBVIEW2_ARM64_SHA256 ?? null,
  },
};

function log(msg) {
  process.stderr.write(`[win-deps] ${msg}\n`);
}

function run(cmd, args, options = {}) {
  const r = spawnSync(cmd, args, {
    cwd: options.cwd ?? ROOT,
    stdio: options.capture ? 'pipe' : 'inherit',
    shell: options.shell ?? false,
    env: options.env ?? process.env,
  });
  if (r.error) throw r.error;
  if (r.status !== 0) {
    throw new Error(`命令失败 (${r.status}): ${cmd} ${args.join(' ')}`);
  }
  return r;
}

function download(url, dest, sha256) {
  if (fs.existsSync(dest)) {
    if (sha256) {
      const actual = createHash('sha256').update(fs.readFileSync(dest)).digest('hex');
      if (actual === sha256) {
        log(`复用缓存 CAB: ${path.basename(dest)}`);
        return;
      }
      log('CAB 校验失败，重新下载');
      fs.rmSync(dest, { force: true });
    } else {
      log(`复用缓存 CAB: ${path.basename(dest)}`);
      return;
    }
  }
  log(`下载 ${path.basename(dest)}: ${url}`);
  run('curl', ['-fL', '--retry', '3', '--max-time', '900', url, '-o', dest]);
}

function findWebview2Exe(root) {
  if (!fs.existsSync(root)) return null;
  for (const entry of fs.readdirSync(root, { withFileTypes: true })) {
    const p = path.join(root, entry.name);
    if (entry.isFile() && entry.name.toLowerCase() === 'msedgewebview2.exe') return p;
    if (entry.isDirectory()) {
      const found = findWebview2Exe(p);
      if (found) return found;
    }
  }
  return null;
}

function expandCab(cab, dest, marker) {
  const exe = findWebview2Exe(dest);
  if (exe && fs.existsSync(marker)) {
    log(`复用已解压运行时: ${path.basename(dest)}`);
    return exe;
  }
  const tmp = `${dest}.tmp`;
  fs.rmSync(tmp, { recursive: true, force: true });
  fs.mkdirSync(tmp, { recursive: true });
  // MSYS2 的 /usr/bin/expand.exe 是 GNU coreutils 的 expand，必须显式用系统 CAB 解压器。
  const systemExpand = path.join(process.env.WINDIR || 'C:\\Windows', 'System32', 'expand.exe');
  const expandExe = fs.existsSync(systemExpand) ? systemExpand : 'expand.exe';
  log(`解压 ${path.basename(cab)} ...`);
  run(expandExe, ['-F:*', cab, tmp]);
  const found = findWebview2Exe(tmp);
  if (!found) {
    fs.rmSync(tmp, { recursive: true, force: true });
    throw new Error(`未在解压结果中找到 msedgewebview2.exe: ${tmp}`);
  }
  fs.rmSync(dest, { recursive: true, force: true });
  fs.renameSync(tmp, dest);
  fs.writeFileSync(marker, 'ok\n');
  return findWebview2Exe(dest);
}

function prepareWebview2(arch) {
  const meta = WEBVIEW2_CABS[arch];
  if (!meta) throw new Error(`无 ${arch} 的 WebView2 运行时下载源`);
  fs.mkdirSync(CACHE, { recursive: true });
  const cab = path.join(CACHE, `webview2-${arch}.cab`);
  const unpacked = path.join(CACHE, `webview2-${arch}`);
  const marker = path.join(CACHE, `webview2-${arch}.ok`);
  download(meta.url, cab, meta.sha256);
  const exe = expandCab(cab, unpacked, marker);
  const dir = path.dirname(exe);
  log(`[${arch}] WebView2 运行时就绪: ${dir}`);
  return dir;
}

const args = process.argv.slice(2);
const archIdx = args.indexOf('--arch');
const arch = archIdx >= 0 ? args[archIdx + 1] : null;
const printDir = args.includes('--print-dir');
if (!arch || !WEBVIEW2_CABS[arch]) {
  log('用法: node scripts/lib/win-portable-deps.mjs --arch x64|x86|arm64 [--print-dir]');
  process.exit(1);
}

try {
  const dir = prepareWebview2(arch);
  process.stdout.write(`${dir}${printDir ? '' : '\n'}`);
} catch (err) {
  log(`准备失败: ${err.message}`);
  process.exit(1);
}
