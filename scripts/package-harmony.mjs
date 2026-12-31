#!/usr/bin/env node
/**
 * Hiwara 鸿蒙电脑（2in1 / API 26）一键打包脚本。
 * 参考 bilibili-download 的鸿蒙方案：
 *   - 桌面端 Vue dist 单文件内联（CSS + JS + tauri-bridge.js），规避 resource://rawfile 下
 *     相对路径 JS/CSS 的 CORS 限制；用 esbuild 合并 Vite 动态分块，避免运行时 import()。
 *   - 同一份 Rust 核心 hiwara-core 编成 ohos-rs NAPI (libhiwara_native.so)，
 *     ArkTS JSProxy → NAPI → hiwara_core::bridge::dispatch，服务器通信全部在 Rust 层。
 *   - 同时安装 arm64-v8a（真机）与 x86_64（模拟器）原生库，一个 HAP 两端可运行。
 *
 * 用法（仓库根目录）：
 *   node scripts/package-harmony.mjs [--arch arm64|x86_64|all] [--build-mode release|debug]
 *                                    [--web-debug] [--debug-panel] [--sign] [--dry-run]
 */
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(SCRIPT_DIR, '..');
const HARMONY = path.join(ROOT, 'harmony');
const NATIVE = path.join(ROOT, 'harmony-native');
const DIST = path.join(ROOT, 'dist');
const RELEASE = path.join(ROOT, 'release');
const WEB = path.join(HARMONY, 'entry', 'src', 'main', 'resources', 'rawfile', 'www');
const BRIDGE = path.join(HARMONY, 'entry', 'src', 'main', 'resources', 'rawfile', 'tauri-bridge.js');
const DEBUG_CONFIG = path.join(HARMONY, 'entry', 'src', 'main', 'ets', 'service', 'DebugConfig.ets');
const PROFILE_FILE = path.join(HARMONY, 'build-profile.json5');
const VERSION = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8')).version;

const ARCHES = {
  arm64: { triple: 'aarch64-unknown-linux-ohos', libs: 'arm64-v8a' },
  x86_64: { triple: 'x86_64-unknown-linux-ohos', libs: 'x86_64' },
};

function log(msg) { console.log(`[hiwara-harmony] ${msg}`); }
function die(msg) { console.error(`[hiwara-harmony] 错误: ${msg}`); process.exit(1); }
function run(cmd, args, opts = {}) {
  log(`执行：${cmd} ${args.join(' ')}`);
  if (opts.dryRun) return;
  execFileSync(cmd, args, { stdio: 'inherit', ...opts });
}
function copyDir(src, dst) {
  fs.mkdirSync(dst, { recursive: true });
  for (const e of fs.readdirSync(src, { withFileTypes: true })) {
    const s = path.join(src, e.name);
    const d = path.join(dst, e.name);
    if (e.isDirectory()) copyDir(s, d);
    else fs.copyFileSync(s, d);
  }
}

const opts = {
  tools: process.env.HARMONY_TOOLS || '',
  arch: 'all',
  buildMode: 'release',
  skipWeb: false,
  skipNative: false,
  webDebug: false,
  debugPanel: false,
  sign: false,
  dryRun: false,
};
for (let i = 2; i < process.argv.length; i += 1) {
  const a = process.argv[i];
  if (a === '--') continue;
  if (a === '--arch') opts.arch = process.argv[++i];
  else if (a === '--build-mode') opts.buildMode = process.argv[++i];
  else if (a === '--tools') opts.tools = process.argv[++i];
  else if (a === '--skip-web') opts.skipWeb = true;
  else if (a === '--skip-native') opts.skipNative = true;
  else if (a === '--web-debug') opts.webDebug = true;
  else if (a === '--debug-panel') opts.debugPanel = true;
  else if (a === '--sign') opts.sign = true;
  else if (a === '--dry-run') opts.dryRun = true;
  else die(`未知参数 ${a}`);
}
let archs;
if (opts.arch === 'all') archs = ['arm64', 'x86_64'];
else if (ARCHES[opts.arch]) archs = [opts.arch];
else die(`未知架构 ${opts.arch}（arm64 / x86_64 / all）`);
if (!['release', 'debug'].includes(opts.buildMode)) die(`未知构建模式 ${opts.buildMode}`);

// ---------------------------------------------------------------------------
// 1. 定位 DevEco / command-line-tools
// ---------------------------------------------------------------------------
function toolLayout(rootInput) {
  const root = path.resolve(rootInput);
  const nodeCandidates = [
    path.join(root, 'tools', 'node', 'node.exe'),
    path.join(root, 'tool', 'node', 'node.exe'),
    path.join(root, 'node', 'node.exe'),
  ];
  const hvigorCandidates = [
    path.join(root, 'tools', 'hvigor', 'bin', 'hvigorw.js'),
    path.join(root, 'hvigor', 'bin', 'hvigorw.js'),
  ];
  const sdkCandidates = [path.join(root, 'sdk'), path.join(root, '..', 'sdk')];
  const node = nodeCandidates.find((p) => fs.existsSync(p));
  const hvigor = hvigorCandidates.find((p) => fs.existsSync(p));
  const sdk = sdkCandidates.find((p) => fs.existsSync(p));
  return node && hvigor && sdk ? { root, node, hvigor, sdk } : null;
}
function discoverTools() {
  const candidates = [];
  const push = (p) => { if (p && !candidates.includes(p)) candidates.push(p); };
  push(opts.tools);
  if (process.platform === 'win32') {
    const pf = process.env.ProgramFiles || 'C:\\Program Files';
    push(path.join(pf, 'Huawei', 'DevEco Studio', 'tools'));
    push(path.join(pf, 'Huawei', 'DevEco Studio'));
    push(path.join(process.env.USERPROFILE || 'C:\\Users', 'command-line-tools'));
  } else {
    push('/opt/huawei/DevEco Studio/tools');
    push(path.join(process.env.HOME || '', 'command-line-tools'));
  }
  for (const c of candidates) {
    const layout = toolLayout(c);
    if (layout) return layout;
  }
  die('未找到鸿蒙命令行工具，请安装 DevEco Studio 或用 --tools 指定根目录');
}
const LAYOUT = discoverTools();
const NODE_EXE = LAYOUT.node;
const HVIGORW = LAYOUT.hvigor;
const SDK_ROOT = LAYOUT.sdk;
const OHOS_SDK = path.join(SDK_ROOT, 'default', 'openharmony');
const NDK = path.join(OHOS_SDK, 'native');
const SYSROOT = path.join(NDK, 'sysroot');
const HDC = path.join(OHOS_SDK, 'toolchains', process.platform === 'win32' ? 'hdc.exe' : 'hdc');
for (const p of [NODE_EXE, HVIGORW, NDK, SYSROOT]) {
  if (!fs.existsSync(p)) die(`缺少鸿蒙工具链：${p}`);
}
log(`命令行工具：${LAYOUT.root}`);
log(`HarmonyOS SDK：${OHOS_SDK}`);
log(`目标架构：${archs.join(' + ')} · ${opts.buildMode}`);

// ---------------------------------------------------------------------------
// 2. 同步桌面端前端并生成单文件内联 index.html（参考 bilibili-download）
// ---------------------------------------------------------------------------
function syncWeb() {
  if (!fs.existsSync(path.join(DIST, 'index.html'))) die('缺少 dist/index.html，请先 npm run build');
  if (!fs.existsSync(BRIDGE)) die(`缺少原生桥：${BRIDGE}`);
  const esbuild = require('esbuild');
  const assets = path.join(DIST, 'assets');
  const css = fs.readdirSync(assets).find((f) => f.endsWith('.css'));
  const mainJs = fs.readdirSync(assets).find((f) => /^index-.*\.js$/.test(f));
  if (!css || !mainJs) die(`桌面端 dist/assets 缺少 CSS 或入口 JS：${assets}`);

  // 用 esbuild 把 Vite 的动态分块合并为单个 ESM，避免运行时 import("assets/...") 被 CORS 拦截。
  const bundle = esbuild.buildSync({
    entryPoints: [path.join(assets, mainJs)],
    bundle: true,
    format: 'esm',
    platform: 'browser',
    target: 'es2022',
    write: false,
    logLevel: 'silent',
  }).outputFiles[0].text;

  // rawfile/www/index.html 下，把 Vite 的绝对 /assets/... 重写为相对路径。
  const rewrite = (text) => text
    .replace(/(["'`(])\/(assets|fonts|logo-square_2\.0\.svg|vite\.svg)/g, '$1$2');
  const bridge = fs.readFileSync(BRIDGE, 'utf8');
  const html =
    '<!DOCTYPE html><html lang="zh-CN"><head><meta charset="UTF-8" />' +
    '<meta name="viewport" content="width=device-width, initial-scale=1.0" />' +
    '<title>Hiwara</title>' +
    `<style>${rewrite(fs.readFileSync(path.join(assets, css), 'utf8'))}</style>` +
    `<script>${bridge}</script>` +
    `<script type="module">${rewrite(bundle)}</script></head>` +
    '<body><div id="app"></div></body></html>';

  if (opts.dryRun) {
    log(`[dry-run] 同步 dist → ${WEB}，重建内联 index.html（${(html.length / 1024).toFixed(0)} KiB）`);
    return;
  }
  fs.rmSync(WEB, { recursive: true, force: true });
  copyDir(DIST, WEB);
  fs.writeFileSync(path.join(WEB, 'index.html'), html, 'utf8');
  log(`已同步前端：rawfile/www/index.html（${(html.length / 1024).toFixed(0)} KiB，单文件内联）`);
}
if (!opts.skipWeb) syncWeb();
else log('跳过前端同步（--skip-web）');

// ---------------------------------------------------------------------------
// 3. 交叉编译 hiwara-native NAPI（OHOS NDK / ohos-rs）
// ---------------------------------------------------------------------------
function buildNative() {
  const linker = path.join(NDK, 'llvm', 'bin', process.platform === 'win32' ? 'clang.exe' : 'clang');
  const ar = path.join(NDK, 'llvm', 'bin', process.platform === 'win32' ? 'llvm-ar.exe' : 'llvm-ar');
  for (const arch of archs) {
    const cfg = ARCHES[arch];
    const upper = cfg.triple.toUpperCase().replace(/-/g, '_');
    const env = {
      ...process.env,
      OHOS_NDK_HOME: NDK,
      DEVECO_SDK_HOME: SDK_ROOT,
      [`CARGO_TARGET_${upper}_LINKER`]: linker,
      [`CC_${cfg.triple.replace(/-/g, '_')}`]: linker,
      [`AR_${cfg.triple.replace(/-/g, '_')}`]: ar,
      RUSTFLAGS: '',
      CARGO_ENCODED_RUSTFLAGS: [
        '-C', `link-arg=--target=${cfg.triple}`,
        '-C', `link-arg=--sysroot=${SYSROOT}`,
        '-C', 'link-arg=-fuse-ld=lld',
      ].join('\x1f'),
    };
    if (!opts.dryRun) {
      const installed = execFileSync('rustup', ['target', 'list', '--installed'], { encoding: 'utf8' });
      if (!installed.split(/\s+/).includes(cfg.triple)) run('rustup', ['target', 'add', cfg.triple]);
    }
    run('cargo', ['build', '--release', '--target', cfg.triple, '-p', 'hiwara-native'], { cwd: NATIVE, env });
    const so = path.join(NATIVE, 'target', cfg.triple, 'release', 'libhiwara_native.so');
    const dest = path.join(HARMONY, 'entry', 'libs', cfg.libs, 'libhiwara_native.so');
    if (opts.dryRun) {
      log(`[dry-run] 复制 ${so} → ${dest}`);
      continue;
    }
    if (!fs.existsSync(so)) die(`未找到 NAPI 产物 ${so}`);
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.copyFileSync(so, dest);
    log(`已安装原生库：${path.relative(ROOT, dest)}（${(fs.statSync(dest).size / 1024 / 1024).toFixed(1)} MiB）`);
  }
}
if (!opts.skipNative) buildNative();
else log('跳过 NAPI 构建（--skip-native）');

// ---------------------------------------------------------------------------
// 4. 签名与调试开关（临时注入，构建后恢复）
// ---------------------------------------------------------------------------
let originalProfile = null;
let originalDebugConfig = null;
function injectSigning() {
  const keys = {
    storeFile: 'HARMONY_SIGN_STORE_FILE',
    storePassword: 'HARMONY_SIGN_STORE_PASSWORD',
    keyAlias: 'HARMONY_SIGN_KEY_ALIAS',
    keyPassword: 'HARMONY_SIGN_KEY_PASSWORD',
    certpath: 'HARMONY_SIGN_CERT',
    profile: 'HARMONY_SIGN_PROFILE',
  };
  const material = {};
  for (const [field, envName] of Object.entries(keys)) {
    if (!process.env[envName]) die(`--sign 需要环境变量 ${envName}`);
    material[field] = process.env[envName];
  }
  material.signAlg = process.env.HARMONY_SIGN_ALG || 'SHA256withECDSA';
  originalProfile = fs.readFileSync(PROFILE_FILE, 'utf8');
  const signing = [{ name: 'default', type: 'HarmonyOS', material }];
  const next = originalProfile.replace(/("signingConfigs"\s*:\s*)\[[^\]]*\]/, `$1${JSON.stringify(signing)}`);
  if (next === originalProfile) die(`无法在 ${PROFILE_FILE} 中定位 signingConfigs`);
  if (!opts.dryRun) fs.writeFileSync(PROFILE_FILE, next, 'utf8');
  log('已临时注入签名配置');
}
function injectDebugFlags() {
  if (!opts.webDebug && !opts.debugPanel) return;
  originalDebugConfig = fs.readFileSync(DEBUG_CONFIG, 'utf8');
  let next = originalDebugConfig;
  if (opts.webDebug) next = next.replace('const FORCE_WEB_DEBUG: boolean = false;', 'const FORCE_WEB_DEBUG: boolean = true;');
  if (opts.debugPanel) next = next.replace('const FORCE_PANEL: boolean = false;', 'const FORCE_PANEL: boolean = true;');
  if (next === originalDebugConfig) die(`无法在 ${DEBUG_CONFIG} 中定位调试开关`);
  if (!opts.dryRun) fs.writeFileSync(DEBUG_CONFIG, next, 'utf8');
  log(`已临时开启调试开关：web-debug=${opts.webDebug}，debug-panel=${opts.debugPanel}`);
}
if (opts.sign) injectSigning();
injectDebugFlags();

// ---------------------------------------------------------------------------
// 5. hvigor 打包 HAP
// ---------------------------------------------------------------------------
try {
  run(NODE_EXE, [
    HVIGORW, '--mode', 'module', '-p', 'product=default',
    '-p', `buildMode=${opts.buildMode}`, 'assembleHap', '--no-daemon',
  ], {
    cwd: HARMONY,
    dryRun: opts.dryRun,
    env: {
      ...process.env,
      DEVECO_SDK_HOME: SDK_ROOT,
      DEVECO_NODE_HOME: path.dirname(NODE_EXE),
      NODE_HOME: path.dirname(NODE_EXE),
      OHOS_SDK_HOME: OHOS_SDK,
    },
  });

  const found = [];
  function walk(dir) {
    if (!fs.existsSync(dir)) return;
    for (const name of fs.readdirSync(dir)) {
      const p = path.join(dir, name);
      if (fs.statSync(p).isDirectory()) walk(p);
      else if (name.endsWith('.hap') && !name.includes('ohosTest')) found.push(p);
    }
  }
  walk(path.join(HARMONY, 'entry', 'build'));
  walk(path.join(HARMONY, 'build'));
  if (!found.length && !opts.dryRun) die('未找到 HAP 产物');
  found.sort((a, b) => fs.statSync(b).mtimeMs - fs.statSync(a).mtimeMs);
  fs.mkdirSync(RELEASE, { recursive: true });
  const label = opts.arch === 'all' ? 'all' : opts.arch;
  const suffix = opts.sign ? 'signed' : 'unsigned';
  const out = path.join(RELEASE, `hiwara_${VERSION}_harmony_${label}_${opts.buildMode}_${suffix}.hap`);
  if (!opts.dryRun) {
    fs.copyFileSync(found[0], out);
    log(`产物：${out} (${(fs.statSync(out).size / 1024 / 1024).toFixed(1)} MiB)`);
    log(`安装命令：${HDC} -t <设备ID> app install -r "${out}"`);
  } else {
    log(`[dry-run] 产物将复制到 ${out}`);
  }
} finally {
  if (originalProfile !== null && !opts.dryRun) {
    fs.writeFileSync(PROFILE_FILE, originalProfile, 'utf8');
    log('已恢复 build-profile.json5 原始签名配置');
  }
  if (originalDebugConfig !== null && !opts.dryRun) {
    fs.writeFileSync(DEBUG_CONFIG, originalDebugConfig, 'utf8');
    log('已恢复 DebugConfig.ets 原始调试开关');
  }
}
