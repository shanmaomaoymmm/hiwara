/**
 * Hiwara 全平台统一打包入口（参考 bilibili-download scripts/package-all.mjs）。
 *
 * 宿主入口与能力边界（Windows 与 Linux 入口分离，不混用）：
 *   - Windows 宿主：原生入口 package_app_windows.ps1 / scripts/compat/build-compat.mjs；
 *     安装 WSL + WSL 内 Docker + Linux 依赖后可经 WSL 打包 Linux / macOS。
 *   - Linux 宿主：原生入口 package_app_linux_*.sh；仅可打包 Linux / macOS / HarmonyOS，
 *     缺少 MSVC / NSIS / WiX / WebView2 CAB 等工具，不能打包 Windows 与 Android。
 *
 * 前置依赖由用户预先安装，脚本只检查、不自动安装。
 *
 * 用法（仓库根目录）：
 *   node scripts/package-all.mjs --dry-run              # 只打印预检与待执行矩阵，不打包
 *   node scripts/package-all.mjs --check-only           # 只做环境预检
 *   node scripts/package-all.mjs                        # 按清单打包全部支持组合
 *   node scripts/package-all.mjs --platform win --arch x64 --type setup
 *   node scripts/package-all.mjs --skip-wincompat --skip-harmony
 *
 * 架构与格式清单见 scripts/lib/package-matrix.mjs；不支持的组合自动跳过并说明原因。
 */
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync, renameSync, unlinkSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { checkEnv, formatEnvReport } from './lib/package-env.mjs';
import { PLATFORMS, RUNNERS, expandMatrix } from './lib/package-matrix.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const RELEASE = path.join(ROOT, 'release');
const IS_WIN = process.platform === 'win32';

const argv = process.argv.slice(2).filter((a) => a !== '--');
const opts = {
  platforms: [],
  archs: [],
  types: [],
  dryRun: false,
  checkOnly: false,
  harmonyMode: 'release',
  mode: process.env.HIWARA_PACKAGE_MODE || 'auto',
};

function splitValues(raw) {
  return String(raw).split(',').map((s) => s.trim()).filter(Boolean);
}

for (let i = 0; i < argv.length; i += 1) {
  const a = argv[i];
  if (a === '--platform' || a === '--platforms') opts.platforms.push(...splitValues(argv[++i]));
  else if (a.startsWith('--platform=')) opts.platforms.push(...splitValues(a.slice('--platform='.length)));
  else if (a === '--arch' || a === '--archs') opts.archs.push(...splitValues(argv[++i]));
  else if (a.startsWith('--arch=')) opts.archs.push(...splitValues(a.slice('--arch='.length)));
  else if (a === '--type' || a === '--types') opts.types.push(...splitValues(argv[++i]));
  else if (a.startsWith('--type=')) opts.types.push(...splitValues(a.slice('--type='.length)));
  else if (a === '--dry-run') opts.dryRun = true;
  else if (a === '--check-only') opts.checkOnly = true;
  else if (a.startsWith('--harmony-mode=')) opts.harmonyMode = a.slice('--harmony-mode='.length);
  else if (a.startsWith('--mode=')) opts.mode = a.slice('--mode='.length);
  else if (a.startsWith('--skip-')) {
    const name = a.slice('--skip-'.length);
    if (name === 'all') opts.platforms = [];
    else if (PLATFORMS[name]) {
      // 用空集合标记跳过：最终 platforms = 全量 - skip
      opts.platforms = ['__all__', ...opts.platforms.filter((p) => p !== name), `__skip_${name}`];
    } else throw new Error(`未知跳过项: ${name}`);
  } else if (a === '-h' || a === '--help') {
    process.stdout.write(
      'Hiwara 全平台打包入口\n\n'
      + '  node scripts/package-all.mjs [选项]\n\n'
      + '选项：\n'
      + '  --platform win|wincompat|linux|macos|android|harmony|ios|all   （可逗号分隔）\n'
      + '  --arch <架构列表|all>                                     （可逗号分隔）\n'
      + '  --type <包类型列表|all>                                   （可逗号分隔）\n'
      + '  --skip-<platform>                                         跳过某平台\n'
      + '  --harmony-mode=release|debug                              鸿蒙构建模式，默认 release\n'
      + '  --check-only                                              仅执行环境预检\n'
      + '  --dry-run                                                 只打印预检与命令，不打包\n'
      + '  --help                                                    显示帮助\n\n'
      + '宿主能力：\n'
      + '  Windows 宿主：可打包全部平台（Linux / macOS 经 WSL；原生入口 package_app_windows.ps1）\n'
      + '  Linux 宿主：可打包 Linux / macOS / HarmonyOS（原生入口 package_app_linux_*.sh）；\n'
      + '              缺少 Windows / Android 工具链，win / wincompat / android 自动跳过\n\n'
      + '前置依赖不会自动安装：Windows 需 WSL + Docker + Linux 依赖；Linux 需 Docker + Linux 依赖。\n',
    );
    process.exit(0);
  } else {
    throw new Error(`未知参数: ${a}`);
  }
}

// 解析最终平台集合（支持 --skip-* 与显式指定混用）
let selectedPlatforms;
if (opts.platforms.includes('__all__')) {
  const skipped = new Set(opts.platforms.filter((p) => p.startsWith('__skip_')).map((p) => p.slice(7)));
  const explicit = opts.platforms.filter((p) => p !== '__all__' && !p.startsWith('__skip_'));
  if (explicit.length > 0) {
    selectedPlatforms = explicit.filter((p) => !skipped.has(p));
  } else {
    selectedPlatforms = Object.keys(PLATFORMS).filter((p) => !skipped.has(p));
  }
} else {
  const all = opts.platforms.length === 0 || opts.platforms.includes('all');
  selectedPlatforms = all ? Object.keys(PLATFORMS) : opts.platforms.filter((p) => p !== 'all');
}
function log(msg) {
  process.stdout.write(`[package-all] ${msg}\n`);
}

for (const p of selectedPlatforms) {
  if (!PLATFORMS[p]) throw new Error(`未知平台: ${p}（可选 ${Object.keys(PLATFORMS).join(', ')}）`);
}

/** Linux 宿主缺少 Windows / Android 原生工具链；Windows 宿主可经 WSL 打包全部平台。 */
const WINDOWS_HOST_ONLY = new Set(['win', 'wincompat', 'android']);
if (!IS_WIN) {
  const blocked = selectedPlatforms.filter((p) => WINDOWS_HOST_ONLY.has(p));
  selectedPlatforms = selectedPlatforms.filter((p) => !WINDOWS_HOST_ONLY.has(p));
  for (const p of blocked) {
    log(`  [跳过] ${p}: Linux 宿主缺少 Windows / Android 工具链（MSVC、NSIS、WiX、WebView2 CAB、Gradle），请在 Windows 宿主执行`);
  }
}

const version = JSON.parse(readFileSync(path.join(ROOT, 'src-tauri/tauri.conf.json'), 'utf8')).version;
const items = expandMatrix({
  platforms: selectedPlatforms,
  archs: opts.archs,
  types: opts.types,
  version,
});
const supported = items.filter((i) => i.supported);
const skipped = items.filter((i) => !i.supported);

log(`版本: ${version} · 目标组合 ${supported.length} 项，不支持跳过 ${skipped.length} 项`);
for (const s of skipped) {
  log(`  [跳过] ${s.platform}/${s.arch}/${s.type}: ${s.reason}`);
}
if (supported.length === 0) {
  log('没有可执行的组合，退出。');
  process.exit(0);
}

/** Windows 宿主下把项目路径转成 WSL 路径，用于调用 Linux / macOS 脚本。 */
function wslProjectPath() {
  if (!IS_WIN) return null;
  const winPath = ROOT.replace(/\\/g, '/');
  const r = spawnSync('wsl.exe', ['wslpath', winPath], { encoding: 'utf8', windowsHide: true });
  const text = String(r.stdout ?? '').replace(/\0/g, '').trim();
  if (r.status === 0 && text.startsWith('/')) return text;
  const m = /^([A-Za-z]):\//.exec(ROOT);
  if (!m) throw new Error(`无法将 ${ROOT} 转换为 WSL 路径`);
  return `/mnt/${m[1].toLowerCase()}/${ROOT.slice(3).replace(/\\/g, '/')}`;
}

/** 把底层调用包装为 { cmd, args, note }；Windows 上 Linux/macOS 调用经 WSL。 */
function withWsl(script, args, note = '') {
  if (!IS_WIN) return { cmd: 'bash', args: [path.join(ROOT, script), ...args], note };
  const wslDir = wslProjectPath();
  const inner = `cd '${wslDir}' && bash '${script}' ${args.join(' ')}`;
  return { cmd: 'wsl.exe', args: ['bash', '-lc', inner], note: `${note}（经 WSL）` };
}

function winPs(script, args, note = '') {
  return {
    cmd: 'powershell.exe',
    args: ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', path.join(ROOT, script), ...args],
    note,
  };
}

function nodeScript(script, args, note = '') {
  return { cmd: process.execPath, args: [path.join(ROOT, script), ...args], note };
}

/** 在 WSL 的指定 Docker 构建镜像内执行脚本（macOS / loong64 等专用工具链）。 */
function withWslLinuxDocker(image, entry, args, note = '') {
  const inner = `docker run --rm -v "$(pwd):/work" -w /work ${image} ${entry} ${args.join(' ')}`;
  if (!IS_WIN) return { cmd: 'bash', args: ['-lc', `cd '${ROOT}' && ${inner}`], note };
  return { cmd: 'wsl.exe', args: ['bash', '-lc', `cd '${wslProjectPath()}' && ${inner}`], note: `${note}（经 WSL Docker 镜像）` };
}

/** macOS 交叉编译工具链封装在 hiwara-macos-builder:local 镜像内，经 Docker 执行。 */
function macosDocker(script, args, note = '') {
  return withWslLinuxDocker('hiwara-macos-builder:local', `bash '${script}'`, args, note);
}

/** 按平台聚合成尽量少的底层脚本调用。 */
function buildCommands() {
  const cmds = [];
  const byPlatform = (p) => supported.filter((i) => i.platform === p);

  const win = byPlatform('win');
  if (win.length) {
    const archs = [...new Set(win.map((i) => i.arch))];
    const bundleMap = { setup: 'nsis', msi: 'msi', portable: 'portable', 'portable-noenv': 'portable-noenv' };
    const bundles = [...new Set(win.map((i) => bundleMap[i.type]))];
    cmds.push(winPs('package_app_windows.ps1', ['--arch', ...archs, '--bundle', ...bundles], 'Windows 通用版'));
  }

  const compat = byPlatform('wincompat');
  if (compat.length) {
    const archs = [...new Set(compat.map((i) => i.arch))];
    const types = [...new Set(compat.map((i) => i.type))];
    cmds.push(nodeScript('scripts/compat/build-compat.mjs', ['--arch', archs.join(','), '--type', types.join(',')], 'Windows 兼容版'));
  }

  const linux = byPlatform('linux');
  if (linux.length) {
    // Docker 构建 deb / rpm（amd64 / i386 / arm64 / riscv64）
    const dockerItems = linux.filter((i) => ['deb', 'rpm'].includes(i.type)
      && ['amd64', 'i386', 'arm64', 'riscv64'].includes(i.arch));
    const dockerArchs = [...new Set(dockerItems.map((i) => i.arch))];
    const dockerTypes = [...new Set(dockerItems.map((i) => i.type))];
    if (dockerArchs.length) {
      cmds.push(withWsl('package_app_linux_docker.sh', ['--arch', ...dockerArchs, '--bundle', ...dockerTypes], 'Linux deb/rpm'));
    }
    // 自包含依赖环境的 tar.gz / AppImage（amd64 / arm64 / riscv64）
    const fullArchs = [...new Set(linux.filter((i) => ['tgz-full', 'appimage-full'].includes(i.type)
      && ['amd64', 'i386', 'arm64', 'riscv64'].includes(i.arch)).map((i) => i.arch))];
    if (fullArchs.length) {
      cmds.push(withWsl('package_app_linux_appimage_targz.sh', ['--arch', ...fullArchs, '--variant', 'linux-full'], 'Linux 自包含依赖环境'));
      if (fullArchs.includes('riscv64')) {
        cmds.push(withWsl('package_app_linux_riscv64_appimage.sh', [], 'RISC-V AppImage'));
      }
    }
    // 华为海思 / 麒麟 Kirin（arm64）
    if (linux.some((i) => i.type === 'tgz-hw')) {
      cmds.push(withWsl('scripts/package-linux-hw.sh', [], 'Linux 华为海思依赖环境'));
    }
    // loong64：独立 sysroot + 手工 deb / tgz
    const loongTypes = [...new Set(linux.filter((i) => i.arch === 'loong64').map((i) => (i.type === 'deb' ? 'deb' : 'tgz-full')))];
    if (loongTypes.length) {
      cmds.push(withWslLinuxDocker('hiwara-builder-loong64', 'bash scripts/package-linux-loong.sh',
        ['--type', loongTypes.join(',')], 'Linux loong64 deb/tgz'));
    }
  }

  const macos = byPlatform('macos');
  if (macos.length) {
    const archs = [...new Set(macos.map((i) => ({ amd64: 'x86_64', arm64: 'aarch64', universal: 'universal' }[i.arch])))];
    const needDmg = macos.some((i) => i.type === 'dmg');
    const needZip = macos.some((i) => i.type === 'zip');
    const type = needDmg && needZip ? 'all' : (needDmg ? 'dmg' : 'zip');
    cmds.push(macosDocker('scripts/macos/build.sh', ['--arch', archs.join(','), '--type', type, '--out', 'release'], 'macOS dmg/zip'));
  }

  const android = byPlatform('android');
  if (android.length) {
    cmds.push(winPs('package_app_android.ps1', [], 'Android APK (split-per-abi)'));
  }

  const harmony = byPlatform('harmony');
  if (harmony.length) {
    cmds.push(nodeScript('scripts/package-harmony.mjs', ['--arch', 'arm64', '--build-mode', opts.harmonyMode], 'HarmonyOS HAP'));
  }

  const ios = byPlatform('ios');
  if (ios.length) {
    cmds.push(IS_WIN
      ? winPs('scripts/ios/build.ps1', [], 'iOS 未签名 IPA')
      : { cmd: 'bash', args: [path.join(ROOT, 'scripts/ios/build.sh')], note: 'iOS 未签名 IPA' });
  }

  return cmds;
}

const commands = buildCommands();
log(`待执行底层步骤: ${commands.length}`);
for (const c of commands) {
  log(`  [执行] ${c.note || c.cmd}: ${c.cmd} ${c.args.join(' ')}`);
}

/** 环境预检：只有涉及 Linux/macOS 打包时才要求 Docker 与 Linux 工具链。 */
const needLinuxToolchain = commands.some((c) => c.cmd === 'wsl.exe' || c.cmd === 'bash');
const env = checkEnv({ needLinuxToolchain });
log(formatEnvReport(env));

if (opts.checkOnly) process.exit(env.ok ? 0 : 1);
if (opts.dryRun) {
  if (!env.ok) log('[!] 预检未通过；dry-run 仅展示矩阵与命令，不执行构建。');
  log('dry-run 结束，未执行构建。');
  process.exit(0);
}
if (!env.ok) {
  log('环境预检未通过，未执行任何打包步骤。');
  process.exit(1);
}

for (const c of commands) {
  log(`=== ${c.note || c.cmd} 开始 ===`);
  // 不经 cmd.exe 解释参数：否则 WSL 命令中的 && 会被拆开，后半段误在本地 Windows shell 执行
  const r = spawnSync(c.cmd, c.args, {
    cwd: ROOT,
    stdio: 'inherit',
    shell: false,
    windowsHide: false,
  });
  if (r.error) throw r.error;
  if (r.status !== 0) {
    throw new Error(`步骤失败: ${c.note || c.cmd}（退出码 ${r.status}）`);
  }
  log(`=== ${c.note || c.cmd} 完成 ===`);
}

/** 将底层脚本的旧命名产物移动为矩阵标准名（不留重复副本），再汇总 SHA256SUMS。 */
const LEGACY_MAP = {
  win: (arch, type) => ({ setup: `hiwara_${version}_win_${arch}.exe`, msi: `hiwara_${version}_win_${arch}.msi` }[type]),
  wincompat: (arch, type) => (type === 'portable' ? `hiwara_${version}_wincompat_${arch}_portable.zip` : undefined),
  linux: (arch, type) => ({
    deb: `hiwara_${version}_linux_${arch}.deb`,
    rpm: `hiwara_${version}_linux_${arch}.rpm`,
    'tgz-full': `hiwara_${version}_linux-full_${arch}.tar.gz`,
    'appimage-full': `hiwara_${version}_linux-full_${arch}.AppImage`,
  }[type]),
  macos: (arch, type) => {
    const label = { amd64: 'x64', arm64: 'arm64', universal: 'universal' }[arch];
    return `hiwara_${version}_mac_${label}.${type === 'dmg' ? 'dmg' : 'zip'}`;
  },
  android: (arch) => `hiwara_${version}_android_${{ armhf: 'armv7', arm64: 'aarch64', i386: 'x86', amd64: 'x86_64' }[arch]}.apk`,
  harmony: () => `hiwara_${version}_harmony_arm64_release_unsigned.hap`,
};

if (existsSync(RELEASE)) {
  for (const item of supported) {
    const legacy = LEGACY_MAP[item.platform]?.(item.arch, item.type);
    if (!legacy || legacy === item.artifact) continue;
    const src = path.join(RELEASE, legacy);
    const dst = path.join(RELEASE, item.artifact);
    if (!existsSync(src)) continue;
    if (!existsSync(dst)) {
      renameSync(src, dst);
      log(`[归一化] ${legacy} → ${item.artifact}`);
    } else {
      const sha = (p) => createHash('sha256').update(readFileSync(p)).digest('hex');
      if (sha(src) === sha(dst)) {
        unlinkSync(src);
        log(`[去重] 删除重复旧命名 ${legacy}`);
      } else {
        log(`[警告] ${item.artifact} 已存在且内容与 ${legacy} 不同，保留两者`);
      }
    }
  }
  const files = readdirSync(RELEASE)
    .filter((f) => f.startsWith(`hiwara_${version}_`) && /\.(exe|msi|zip|deb|rpm|tar\.gz|AppImage|dmg|apk|hap|ipa)$/.test(f))
    .sort();
  if (files.length > 0) {
    const lines = files.map((f) => `${createHash('sha256').update(readFileSync(path.join(RELEASE, f))).digest('hex')} *${f}`);
    writeFileSync(path.join(RELEASE, 'SHA256SUMS'), `${lines.join('\n')}\n`);
    log(`已汇总 ${lines.length} 个产物到 release/SHA256SUMS`);
  }
}

log('全部执行完成。产物目录: release/');
