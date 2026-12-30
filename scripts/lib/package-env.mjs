/**
 * 打包环境预检（只检查，不自动安装）。
 *
 * 约定（由用户明确要求）：
 *   - Windows 宿主：用户需要已经安装 WSL、Docker（WSL 内可用）及相关 Linux 依赖；
 *     打包 Linux / macOS 包时通过 WSL 执行 Docker 构建。
 *   - Linux 宿主：用户需要已经安装 Docker 及相关 Linux 依赖；直接执行 Docker 构建。
 *
 * 脚本不会尝试自动安装 WSL / Docker / 系统包；缺失时给出明确清单并退出。
 */
import { spawnSync } from 'node:child_process';

/** 交叉编译与打包所需 Linux 依赖。required 缺失即阻断，optional 仅提示。 */
const LINUX_DEPS = [
  { cmd: 'bash', required: true },
  { cmd: 'node', required: true },
  { cmd: 'npm', required: true },
  { cmd: 'cargo', required: true },
  { cmd: 'rustc', required: true },
  { cmd: 'gcc', required: true },
  { cmd: 'make', required: true },
  { cmd: 'tar', required: true },
  // 以下工具仅在 Docker 构建镜像内使用，宿主缺失不影响打包
  { cmd: 'pkg-config', required: false },
  { cmd: 'zip', required: false },
  { cmd: 'patchelf', required: false },
  { cmd: 'rpmbuild', required: false },
];

function run(cmd, args, opts = {}) {
  return spawnSync(cmd, args, {
    encoding: 'utf8',
    windowsHide: true,
    maxBuffer: 4 * 1024 * 1024,
    ...opts,
  });
}

function ok(r) {
  return !r.error && r.status === 0;
}

/** wsl.exe 常输出 UTF-16LE，需要去掉 NUL 字节。 */
function wslText(r) {
  return String(r.stdout ?? '').replace(/\0/g, '');
}

function checkWsl() {
  if (process.platform !== 'win32') return { ok: false, message: '非 Windows 宿主', distros: [] };
  const status = run('wsl.exe', ['--status']);
  if (!ok(status)) return { ok: false, message: '未检测到 WSL（请先安装并创建 Linux 发行版）', distros: [] };
  const list = run('wsl.exe', ['--list', '--quiet']);
  const distros = wslText(list).split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  if (distros.length === 0) {
    return { ok: false, message: 'WSL 已安装但没有可用的 Linux 发行版', distros: [] };
  }
  return { ok: true, message: `WSL 可用（${distros.length} 个发行版）`, distros };
}

/** 在 WSL 默认发行版中检查命令与 Docker。 */
function checkWslLinux() {
  const script = [
    'command -v docker >/dev/null 2>&1 || { echo "MISSING_CMD:docker"; exit 0; }',
    'docker info >/dev/null 2>&1 || echo "MISSING_DOCKER_DAEMON"',
    ...LINUX_DEPS.map((d) => `command -v ${d.cmd} >/dev/null 2>&1 || echo "MISSING_CMD:${d.cmd}"`),
  ].join('\n');
  const r = run('wsl.exe', ['--', 'bash', '-lc', script]);
  if (!ok(r)) return { ok: false, missing: ['wsl-bash'], optional: [], message: '无法在 WSL 中执行 Linux 依赖检查' };
  const lines = wslText(r).split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
  const missing = [];
  const optional = [];
  for (const line of lines) {
    if (line === 'MISSING_DOCKER_DAEMON') {
      missing.push('docker daemon（WSL 内 Docker 未启动；请启动 Docker Desktop 的 WSL2 集成或 sudo service docker start）');
    } else if (line.startsWith('MISSING_CMD:')) {
      const name = line.slice('MISSING_CMD:'.length);
      const dep = LINUX_DEPS.find((d) => d.cmd === name);
      (dep?.required ? missing : optional).push(name);
    }
  }
  return {
    ok: missing.length === 0,
    missing,
    optional,
    message: missing.length === 0 ? 'WSL 内 Docker 与 Linux 依赖齐备' : `WSL 内缺少 ${missing.length} 项`,
  };
}

/** 在 Linux 宿主机上检查 Docker 与 Linux 依赖。 */
function checkHostLinux() {
  const missing = [];
  const optional = [];
  if (!ok(run('docker', ['info']))) missing.push('docker（或 docker daemon 未启动）');
  for (const dep of LINUX_DEPS) {
    // command 是 shell 内建命令，须经 sh -c 执行，不能直接 spawnSync('command', ...)
    if (!ok(run('sh', ['-c', `command -v ${dep.cmd} >/dev/null 2>&1`]))) {
      (dep.required ? missing : optional).push(dep.cmd);
    }
  }
  return {
    ok: missing.length === 0,
    missing,
    optional,
    message: missing.length === 0 ? 'Docker 与 Linux 依赖齐备' : `缺少 ${missing.length} 项`,
  };
}

/**
 * 执行环境预检。
 *
 * @param {{ needLinuxToolchain?: boolean }} [opts]
 *   needLinuxToolchain=false 时只做宿主识别（用于纯 Windows 原生打包入口）。
 * @returns {{ ok:boolean, host:'win32'|'linux'|'other', checks:Array<{name:string,ok:boolean,message:string}>, missing:string[], optional:string[] }}
 */
export function checkEnv(opts = {}) {
  const needLinuxToolchain = opts.needLinuxToolchain !== false;
  const host = process.platform;
  const checks = [];
  const missing = [];
  const optional = [];

  if (host === 'win32') {
    const wsl = checkWsl();
    checks.push({
      name: 'WSL',
      ok: needLinuxToolchain ? wsl.ok : true,
      message: needLinuxToolchain ? wsl.message : `${wsl.message}（仅打包 Linux/macOS 时需要）`,
    });
    if (needLinuxToolchain) {
      const linux = checkWslLinux();
      checks.push({ name: 'WSL Docker / Linux 依赖', ok: linux.ok, message: linux.message });
      missing.push(...linux.missing);
      optional.push(...linux.optional);
    }
  } else if (host === 'linux') {
    if (needLinuxToolchain) {
      const linux = checkHostLinux();
      checks.push({ name: 'Docker / Linux 依赖', ok: linux.ok, message: linux.message });
      missing.push(...linux.missing);
      optional.push(...linux.optional);
    }
  } else {
    checks.push({ name: '宿主系统', ok: false, message: `不支持的宿主: ${host}（仅支持 Windows / Linux）` });
    missing.push(`仅支持 Windows 或 Linux 宿主，当前为 ${host}`);
  }

  return {
    ok: missing.length === 0 && checks.every((c) => c.ok),
    host,
    checks,
    missing,
    optional,
  };
}

/** 按宿主与缺失项生成可执行的安装指引（只提示，不自动安装）。 */
function buildInstallHints(report) {
  const lines = [];
  // Windows 宿主经 wsl.exe 调用，Linux 宿主直接执行
  const sh = (cmd) => (report.host === 'win32' ? `wsl -- bash -lc "${cmd}"` : cmd);

  if (report.host === 'win32' && report.checks.some((c) => c.name === 'WSL' && !c.ok)) {
    lines.push('  [安装] WSL（管理员 PowerShell，安装后重启并设置 Linux 用户名/密码）：');
    lines.push('      wsl --install -d Debian');
  }

  if (report.missing.some((m) => /docker/i.test(m))) {
    lines.push(`  [安装] ${report.host === 'win32' ? 'WSL 内 Docker' : 'Docker'}：`);
    if (report.host === 'win32') {
      lines.push('      推荐：安装 Docker Desktop 并开启 WSL2 集成（https://docs.docker.com/desktop/wsl/）');
      lines.push(`      或在 WSL 内执行：${sh('sudo apt update && sudo apt install -y docker.io && sudo service docker start')}`);
    } else {
      lines.push('      sudo apt update && sudo apt install -y docker.io');
      lines.push('      sudo systemctl enable --now docker && sudo usermod -aG docker $USER  # 重新登录后生效');
    }
  }

  const needCmds = LINUX_DEPS.filter((d) => d.required && report.missing.includes(d.cmd));
  if (needCmds.length > 0) {
    lines.push(`  [安装] ${report.host === 'win32' ? 'WSL 内' : '本机'}必需 Linux 依赖：`);
    lines.push(`      ${sh('sudo apt update && sudo apt install -y build-essential tar curl ca-certificates')}`);
    if (needCmds.some((d) => d.cmd === 'node' || d.cmd === 'npm')) {
      lines.push(`      ${sh('curl -fsSL https://deb.nodesource.com/setup_22.x | sudo -E bash - && sudo apt install -y nodejs')}`);
    }
    if (needCmds.some((d) => d.cmd === 'cargo' || d.cmd === 'rustc')) {
      lines.push(`      ${sh("curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y")}`);
    }
  }

  if (report.optional.length > 0) {
    const pkgMap = { 'pkg-config': 'pkg-config', zip: 'zip', patchelf: 'patchelf', rpmbuild: 'rpm' };
    const pkgs = report.optional.map((c) => pkgMap[c]).filter(Boolean);
    if (pkgs.length > 0) {
      lines.push('  [安装] 可选依赖（部分包类型需要）：');
      lines.push(`      ${sh(`sudo apt install -y ${pkgs.join(' ')}`)}`);
    }
  }
  return lines;
}

/** 格式化为人类可读的中文预检报告。 */
export function formatEnvReport(report) {
  const lines = ['[package-env] 打包环境预检（依赖需由用户预先安装，脚本不自动安装）'];
  for (const c of report.checks) {
    lines.push(`  ${c.ok ? '[✓]' : '[✗]'} ${c.name}: ${c.message}`);
  }
  if (report.optional.length > 0) {
    lines.push(`  [i] 可选依赖缺失（仅影响部分包类型）: ${report.optional.join(', ')}`);
  }
  if (!report.ok) {
    lines.push('  [!] 缺少必需环境：');
    for (const m of report.missing) lines.push(`      - ${m}`);
  }
  const hints = buildInstallHints(report);
  if (hints.length > 0) {
    lines.push(report.ok
      ? '  [安装指引] 按需手动安装（仅影响部分包类型）：'
      : '  [安装指引] 请手动安装以下依赖后重试：');
    lines.push(...hints);
  }
  if (report.host === 'win32') {
    lines.push('  [i] Windows 原生打包按需依赖：Visual Studio Build Tools（MSVC C++，含 cl.exe/rc.exe）、WiX Toolset v3.14（MSI）、NSIS（exe）、7-Zip（便携包）、Android SDK（APK）');
  }
  return lines.join('\n');
}
