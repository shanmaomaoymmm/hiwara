#!/usr/bin/env node
/**
 * 构建 Hiwara 老版 Windows 兼容绿色包（XP / Vista / Win7）。
 *
 * 组成（与 bilibili-download 兼容架构一致，窗口宿主与 Rust 服务进程分离）：
 *   hiwara-desktop.exe 无 CRT 纯 C 启动器：拉起本机服务 + Supermium + 原生 Win32 窗口
 *   hiwara-compat.exe  Rust 核心 + 本机回环桥接（复用 hiwara-core，CREATE_NO_WINDOW 启动）
 *   bx.dll             老系统 API 垫片（只作用于 hiwara-compat.exe，不污染窗口宿主）
 *   app.ico            传统 BMP 格式图标（XP 可识别）
 *   web/               桌面 Vue dist + compat-bridge.js 注入
 *   browser/Supermium/ Supermium 150 社区 Chromium 内核（支持 XP 及以上）
 *
 * 用法：node scripts/compat/build-compat.mjs [--arch x64|x86|all] [--type portable|setup|msi|all]
 */
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { buildNsisInstaller, buildMsiInstaller } from './build-installers.mjs';

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(SCRIPT_DIR, '../..');
const RELEASE = path.join(ROOT, 'release');
const COMPAT = path.join(ROOT, 'compat');
const DIST = path.join(ROOT, 'dist');
const SEVENZIP = process.env.SEVENZIP || 'C:\\Program Files\\7-Zip\\7z.exe';
const BILI_CACHE = 'C:\\Users\\Qisato\\Desktop\\Code\\bilibili-download\\.deps-cache';
const SUPERMIUM_URL = {
  x64: 'https://github.com/win32ss/Supermium/releases/download/150.0.7871.255/supermium-150.0.7871.255-x64.zip',
  x86: 'https://github.com/win32ss/Supermium/releases/download/150.0.7871.255/supermium-150.0.7871.255-x86.zip',
};
// x64 用 MinGW/GNU + Win7 垫片（兼容 Vista/Win7 x64）；
// x86 用 MSVC 静态 CRT + Win7/XP 双层垫片（实测 XP 可运行，GNU CRT 在 XP 会触发栈保护崩溃）。
const TARGET = { x64: 'x86_64-pc-windows-gnu', x86: 'i686-pc-windows-msvc' };

const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
const VERSION = pkg.version;
const tauriConf = JSON.parse(fs.readFileSync(path.join(ROOT, 'src-tauri', 'tauri.conf.json'), 'utf8'));
const winConf = (tauriConf.app && tauriConf.app.windows && tauriConf.app.windows[0]) || {};
const WINDOW_DEFS = {
  WIN_DEFAULT_W: Number(winConf.width) || 1000,
  WIN_DEFAULT_H: Number(winConf.height) || 600,
  WIN_MIN_W: Number(winConf.minWidth) || 345,
  WIN_MIN_H: Number(winConf.minHeight) || 475,
};

function log(msg) { console.log(`[hiwara-compat] ${msg}`); }
function die(msg) { console.error(`[hiwara-compat] 错误: ${msg}`); process.exit(1); }
function run(cmd, args, opts = {}) {
  execFileSync(cmd, args, { stdio: 'inherit', shell: false, ...opts });
}
function copyDir(src, dst) {
  fs.mkdirSync(dst, { recursive: true });
  for (const entry of fs.readdirSync(src, { withFileTypes: true })) {
    const s = path.join(src, entry.name);
    const d = path.join(dst, entry.name);
    if (entry.isDirectory()) copyDir(s, d);
    else fs.copyFileSync(s, d);
  }
}
/** 显式构造 MSVC 环境，不调用 vcvars*.bat（其内部 reg.exe 可能被安全策略拦截）。 */
function msvcEnv(arch) {
  const pf86 = process.env['ProgramFiles(x86)'] || 'C:\\Program Files (x86)';
  const pf64 = process.env.ProgramFiles || 'C:\\Program Files';
  const roots = [pf64, pf86].map((base) => path.join(base, 'Microsoft Visual Studio'));
  let msvcRoot = '';
  for (const root of roots) {
    if (!fs.existsSync(root)) continue;
    for (const year of ['2026', '2022', '2019']) {
      for (const ed of ['Community', 'Professional', 'Enterprise', 'BuildTools']) {
        const candidate = path.join(root, year, ed, 'VC', 'Tools', 'MSVC');
        if (fs.existsSync(candidate)) { msvcRoot = candidate; break; }
      }
      if (msvcRoot) break;
    }
    if (msvcRoot) break;
  }
  if (!msvcRoot) die('未找到 Visual Studio MSVC 工具链');
  const ver = fs.readdirSync(msvcRoot).filter((d) => /^\d+\./.test(d)).sort().pop();
  const msvc = path.join(msvcRoot, ver);
  const sdkRoot = path.join(pf86, 'Windows Kits', '10');
  const includeRoot = path.join(sdkRoot, 'Include');
  const sdkVer = fs.readdirSync(includeRoot).filter((d) => /^\d+\./.test(d)).sort().pop();
  const sdkInclude = path.join(includeRoot, sdkVer);
  const sdkLib = path.join(sdkRoot, 'Lib', sdkVer);
  const host = arch === 'x64' ? 'x64' : 'x86';
  const target = arch === 'x64' ? 'x64' : 'x86';
  const cl = path.join(msvc, 'bin', `Host${host}`, target, 'cl.exe');
  if (!fs.existsSync(cl)) die(`未找到 cl.exe: ${cl}`);
  return {
    cl,
    rc: path.join(sdkRoot, 'bin', sdkVer, target, 'rc.exe'),
    env: {
      ...process.env,
      INCLUDE: [path.join(msvc, 'include'), path.join(sdkInclude, 'um'),
        path.join(sdkInclude, 'shared'), path.join(sdkInclude, 'ucrt')].join(';'),
      LIB: [path.join(msvc, 'lib', target), path.join(sdkLib, 'um', target),
        path.join(sdkLib, 'ucrt', target)].join(';'),
    },
  };
}

function compileLauncher(out, arch) {
  log(`编译无 CRT 启动器 hiwara-desktop.exe (${arch}) ...`);
  const { cl, rc, env } = msvcEnv(arch);
  const res = path.join(path.dirname(out), `app-${arch}.res`);
  if (!fs.existsSync(rc)) die(`未找到资源编译器: ${rc}`);
  run(rc, ['/nologo', '/fo', res, path.join(SCRIPT_DIR, 'app.rc')],
    { cwd: SCRIPT_DIR, env });
  const defs = Object.entries(WINDOW_DEFS).map(([k, v]) => `/D${k}=${v}`);
  run(cl, [
    '/nologo', '/O1', '/Oi-', '/GS-', '/source-charset:utf-8', '/D_WIN32_WINNT=0x0501',
    ...defs,
    path.join(SCRIPT_DIR, 'launcher.c'),
    '/link', '/NODEFAULTLIB', '/ENTRY:compat_main', '/SUBSYSTEM:WINDOWS',
    'kernel32.lib', 'user32.lib', res, `/OUT:${out}`,
  ], { cwd: SCRIPT_DIR, env });
  // MSVC 默认写 6.0；XP 加载器拒载，只降 PE 版本不改导入表
  execFileSync(process.env.PYTHON || 'python',
    [path.join(SCRIPT_DIR, 'patch_pe_xp.py'), '--version-only', out], { stdio: 'inherit' });
  fs.rmSync(`${out}.xpbak`, { force: true });
  if (!fs.existsSync(out)) die('未生成 hiwara-desktop.exe');
}

function ensureSupermium(arch) {
  const cacheDir = path.join(ROOT, '.workbuddy', 'compat-deps');
  fs.mkdirSync(cacheDir, { recursive: true });
  const zip = path.join(cacheDir, `supermium-150-${arch}.zip`);
  if (fs.existsSync(zip) && fs.statSync(zip).size > 50 * 1024 * 1024) return zip;
  const reused = path.join(BILI_CACHE, `supermium-150-${arch}.zip`);
  if (fs.existsSync(reused)) {
    log(`复用已缓存 Supermium ${arch} 包`);
    fs.copyFileSync(reused, zip);
    return zip;
  }
  log(`下载 Supermium ${arch} ...`);
  run('curl', ['-fL', '--max-time', '900', SUPERMIUM_URL[arch], '-o', zip]);
  return zip;
}

let archs = ['x64'];
let types = ['portable'];
for (let i = 2; i < process.argv.length; i++) {
  if (process.argv[i] === '--arch') {
    const v = process.argv[++i];
    archs = v === 'all' ? ['x64', 'x86'] : v.split(',').map((s) => s.trim()).filter(Boolean);
  } else if (process.argv[i] === '--type') {
    const v = process.argv[++i];
    types = v === 'all' ? ['portable', 'setup', 'msi'] : v.split(',').map((s) => s.trim()).filter(Boolean);
  }
}
if (!fs.existsSync(path.join(DIST, 'index.html'))) die('缺少 dist/index.html，请先构建前端');

fs.mkdirSync(RELEASE, { recursive: true });

for (const arch of archs) {
  if (!TARGET[arch]) die(`未知架构: ${arch}`);
  const triple = TARGET[arch];
  log(`构建 Rust 兼容宿主 (${triple}) ...`);
  const mingw = arch === 'x64' ? 'C:\\msys64\\mingw64\\bin' : 'C:\\msys64\\mingw32\\bin';
  const env = {
    ...process.env,
    PATH: `${mingw};C:\\msys64\\mingw64\\bin;${process.env.PATH}`,
    CC_x86_64_pc_windows_gnu: 'clang.exe',
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER: 'C:\\msys64\\mingw64\\bin\\x86_64-w64-mingw32-gcc.exe',
    CC_i686_pc_windows_gnu: path.join(SCRIPT_DIR, 'clang-x86.bat'),
    CARGO_TARGET_I686_PC_WINDOWS_GNU_LINKER: 'C:\\msys64\\mingw32\\bin\\i686-w64-mingw32-gcc.exe',
    RUSTFLAGS: arch === 'x86' ? '-C target-feature=+crt-static' : (process.env.RUSTFLAGS || ''),
  };
  const exe = path.join(COMPAT, 'target', triple, 'release', 'hiwara-compat.exe');
  // cargo 只按时间戳判断是否需要重链接；先删除已修补的产物，确保拿到干净 exe
  fs.rmSync(exe, { force: true });
  run('cargo', ['build', '--release', '--target', triple], { cwd: COMPAT, env });
  if (!fs.existsSync(exe)) die(`未找到 ${exe}`);
  // 每次 cargo build 都产出全新未修补的 exe；保存原始副本供垫片读取真实 DLL 归属
  fs.rmSync(`${exe}.prewin7`, { force: true });
  fs.rmSync(`${exe}.xpbak`, { force: true });
  fs.copyFileSync(exe, `${exe}.orig`);
  execFileSync(process.env.PYTHON || 'python', [path.join(SCRIPT_DIR, 'prepare_compat_exe.py'), exe, arch], { stdio: 'inherit' });
  if (arch === 'x86') {
    execFileSync(process.env.PYTHON || 'python', [path.join(SCRIPT_DIR, 'prepare_compat_xp.py'), exe], { stdio: 'inherit' });
  }

  const stage = path.join(ROOT, '.workbuddy', `compat-stage-${arch}`);
  fs.rmSync(stage, { recursive: true, force: true });
  fs.mkdirSync(stage, { recursive: true });
  compileLauncher(path.join(stage, 'hiwara-desktop.exe'), arch);
  fs.copyFileSync(exe, path.join(stage, 'hiwara-compat.exe'));
  fs.copyFileSync(path.join(SCRIPT_DIR, `bx_${arch}.dll`), path.join(stage, 'bx.dll'));

  copyDir(DIST, path.join(stage, 'web'));
  fs.copyFileSync(path.join(SCRIPT_DIR, 'app.ico'), path.join(stage, 'app.ico'));
  const htmlPath = path.join(stage, 'web', 'index.html');
  let html = fs.readFileSync(htmlPath, 'utf8');
  // 与 bilibili-download 一致：在第一个 <script type="module"> 之前注入 IPC 重写，
  // 保证 Vue 模块执行前 window.__TAURI_INTERNALS__ / window.isTauri 已就绪。
  const injection = '<script src="/compat-bridge.js"></script>\n    <script type="module"';
  if (!html.includes('/compat-bridge.js')) {
    if (!html.includes('<script type="module"')) die('dist/index.html 未找到 <script type="module">');
    html = html.replace('<script type="module"', injection);
  }
  html = html.replace(/<title>[\s\S]*?<\/title>/i, '<title>Hiwara</title>');
  html = html.replace(/<link[^>]*\brel=["']icon["'][^>]*>/i,
    '<link rel="icon" type="image/x-icon" href="/app.ico" />');
  fs.writeFileSync(htmlPath, html, 'utf8');
  fs.copyFileSync(path.join(COMPAT, 'web', 'compat-bridge.js'), path.join(stage, 'web', 'compat-bridge.js'));

  const zip = ensureSupermium(arch);
  log('解压 Supermium 便携内核 ...');
  const browserDir = path.join(stage, 'browser');
  run(SEVENZIP, ['x', '-y', zip, `-o${browserDir}`, '-x!setup.exe']);
  if (!fs.existsSync(path.join(browserDir, 'Supermium', 'chrome.exe'))) {
    die('Supermium 解压后缺少 browser/Supermium/chrome.exe');
  }

  if (types.includes('portable')) {
    let out = path.join(RELEASE, `hiwara_${VERSION}_wincompat_${arch}_portable.zip`);
    log(`生成 ${out} ...`);
    try {
      fs.rmSync(out, { force: true });
    } catch (e) {
      if (e.code !== 'EBUSY') throw e;
      out = path.join(RELEASE, `hiwara_${VERSION}_wincompat_${arch}_portable_notice.zip`);
      log(`原包被占用，改写入 ${out}`);
    }
    run(SEVENZIP, ['a', '-tzip', '-mx=5', out, '.'], { cwd: stage });
    log(`完成: ${out} (${(fs.statSync(out).size / 1024 / 1024).toFixed(1)} MiB)`);
  }
  if (types.includes('setup')) {
    buildNsisInstaller({
      stage, arch, version: VERSION,
      out: path.join(RELEASE, `hiwara_${VERSION}_wincompat_${arch}_setup.exe`),
    });
  }
  if (types.includes('msi')) {
    buildMsiInstaller({
      stage, arch, version: VERSION,
      out: path.join(RELEASE, `hiwara_${VERSION}_wincompat_${arch}_setup.msi`),
    });
  }
  fs.rmSync(stage, { recursive: true, force: true });
}
