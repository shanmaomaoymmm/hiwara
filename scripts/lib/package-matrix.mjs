/**
 * 打包矩阵：平台 × 格式 × 架构。
 *
 * 以用户清单为准，逐项登记目标产物；当前支持 49 项（含 iOS 未签名 IPA），其余 14 项显式标为
 * unsupported 并给出原因（「组合不支持的可以先不打包」），不伪造产物。
 *
 * 宿主入口分离：Windows 用 ps1 原生入口并可经 WSL 打包 Linux / macOS；
 * Linux 用 sh 原生入口，缺少 Windows / Android 工具链，不能打包 win / wincompat / android。
 * 详见 scripts/package-all.mjs。
 *
 * 产物命名沿用 Hiwara 现有 release/ 约定，并参考 bilibili-download 的后缀：
 *   _setup.exe / _setup.msi / _portable.zip（带依赖环境）/ _portable-noenv.zip
 *   _setup.deb / _setup.rpm / _portable-full.tar.gz / _portable-hw.tar.gz / _portable-full.AppImage
 *   _setup.dmg / _portable.zip / .apk / .hap
 */

export const PLATFORMS = {
  win: {
    label: 'Windows 通用版',
    archs: ['x86', 'x64', 'arm64'],
    types: ['setup', 'msi', 'portable', 'portable-noenv'],
    typeLabels: {
      setup: 'exe',
      msi: 'msi',
      portable: '便携版（带依赖环境）',
      'portable-noenv': '便携版',
    },
    suffix: {
      setup: 'setup.exe',
      msi: 'setup.msi',
      portable: 'portable.zip',
      'portable-noenv': 'portable-noenv.zip',
    },
  },
  wincompat: {
    label: 'Windows 兼容版（XP/Vista/Win7）',
    archs: ['x86', 'x64', 'arm64'],
    types: ['setup', 'msi', 'portable'],
    typeLabels: {
      setup: 'exe（兼容版）',
      msi: 'msi（兼容版）',
      portable: '便携版（兼容版）',
    },
    suffix: {
      setup: 'setup.exe',
      msi: 'setup.msi',
      portable: 'portable.zip',
    },
  },
  linux: {
    label: 'Linux',
    archs: ['i386', 'amd64', 'armhf', 'arm64', 'riscv64', 'loong64'],
    // 华为海思 / 麒麟 Kirin（arm64）专用包通过 tgz-hw 类型单独构建
    types: ['deb', 'rpm', 'tgz-full', 'tgz-hw', 'appimage-full'],
    typeLabels: {
      deb: 'deb',
      rpm: 'rpm',
      'tgz-full': 'tgz（带依赖环境）',
      'tgz-hw': 'tgz（带华为海思依赖环境）',
      'appimage-full': 'appimage（带依赖环境）',
    },
    suffix: {
      deb: 'setup.deb',
      rpm: 'setup.rpm',
      'tgz-full': 'portable-full.tar.gz',
      'tgz-hw': 'portable-hw.tar.gz',
      'appimage-full': 'portable-full.AppImage',
    },
  },
  macos: {
    label: 'macOS',
    archs: ['amd64', 'arm64', 'universal'],
    types: ['dmg', 'zip'],
    typeLabels: {
      dmg: 'dmg',
      zip: 'zip（带依赖环境）',
    },
    suffix: {
      dmg: 'setup.dmg',
      zip: 'portable.zip',
    },
  },
  android: {
    label: 'Android',
    archs: ['armhf', 'arm64', 'i386', 'amd64'],
    types: ['apk'],
    typeLabels: { apk: 'apk' },
    suffix: { apk: '.apk' },
  },
  harmony: {
    label: 'HarmonyOS',
    archs: ['arm64'],
    types: ['hap'],
    typeLabels: { hap: 'hap' },
    suffix: { hap: 'release_unsigned.hap' },
  },
  ios: {
    label: 'iOS',
    archs: ['arm64'],
    types: ['ipa'],
    typeLabels: { ipa: 'ipa（未签名未加密）' },
    suffix: { ipa: 'unsigned.ipa' },
  },
};

/** 底层 runner 清单：package-all.mjs 据此把组合聚合成尽量少的底层调用。
 *  Windows 宿主：win / wincompat / android 原生执行，linux / macos 经 WSL；
 *  Linux 宿主：linux / macos / harmony 直接执行，win / wincompat / android 跳过。 */
export const RUNNERS = {
  win: 'package_app_windows.ps1',
  wincompat: 'scripts/compat/build-compat.mjs',
  linuxDebRpm: 'package_app_linux_docker.sh',
  linuxFull: 'package_app_linux_appimage_targz.sh',
  linuxRiscvAppImage: 'package_app_linux_riscv64_appimage.sh',
  linuxHw: 'scripts/package-linux-hw.sh',
  linuxLoong: 'scripts/package-linux-loong.sh',
  macos: 'scripts/macos/build.sh',
  android: 'package_app_android.ps1',
  harmony: 'scripts/package-harmony.mjs',
  ios: 'scripts/ios/build.ps1',
};

/**
 * 判定某个 (platform, arch, type) 组合当前是否可构建。
 * 返回 { supported:boolean, reason:string }。
 */
export function checkCombination(platform, arch, type) {
  if (platform === 'win') {
    return { supported: true, reason: 'Tauri 原生构建（NSIS / WiX / 便携 zip）' };
  }
  if (platform === 'wincompat') {
    if (arch === 'arm64') return { supported: false, reason: '兼容版仅支持 x86 / x64（Supermium 与垫片无 arm64 产物）' };
    if (type === 'setup' || type === 'msi') {
      return { supported: true, reason: '需本机具备 NSIS / WiX 工具；缺失时该格式自动跳过' };
    }
    return { supported: true, reason: '兼容版便携包（含 Supermium 内核）' };
  }
  if (platform === 'linux') {
    if (arch === 'i386') {
      if (type === 'tgz-hw') return { supported: false, reason: '华为海思依赖环境仅面向 arm64' };
      return { supported: true, reason: 'Debian trixie i386 multiarch 交叉编译（i686-unknown-linux-gnu）+ AppImage i686 runtime' };
    }
    if (arch === 'loong64') {
      if (type === 'rpm') return { supported: false, reason: 'rpmbuild 不支持 loongarch64；该架构提供 deb 与 tgz（带依赖环境）' };
      if (type === 'appimage-full') return { supported: false, reason: 'AppImage type2-runtime 无 loong64 官方产物' };
      if (type === 'tgz-hw') return { supported: false, reason: '华为海思依赖环境仅面向 arm64' };
      return { supported: true, reason: 'Debian sid loong64 独立 sysroot 交叉编译；tauri-bundler 不认 loongarch64，deb 由 dpkg-deb 手工构造' };
    }
    // amd64 / arm64 / riscv64 有对应 Docker 构建镜像
    if (!['amd64', 'arm64', 'riscv64'].includes(arch)) {
      return { supported: false, reason: `缺少 ${arch} 的 Docker 交叉构建镜像 / sysroot` };
    }
    if (type === 'tgz-hw') {
      return arch === 'arm64'
        ? { supported: true, reason: 'arm64 华为海思 / 麒麟 Kirin 专用包：内置 Debian Mesa 25 + mesa 兼容 shim' }
        : { supported: false, reason: '华为海思依赖环境仅面向 arm64' };
    }
    if (type === 'appimage-full' && arch === 'riscv64') {
      return { supported: true, reason: 'RISC-V AppImage 由 package_app_linux_riscv64_appimage.sh 交叉编译 runtime' };
    }
    return { supported: true, reason: 'Docker 内 Tauri 构建 + 自包含依赖环境' };
  }
  if (platform === 'macos') {
    return arch === 'universal'
      ? { supported: true, reason: 'Linux 容器内 cargo-zigbuild 双架构编译 + rcodesign 合并 Universal（dmg/zip）' }
      : { supported: true, reason: 'Linux 容器内 cargo-zigbuild 交叉编译 + dmg/zip' };
  }
  if (platform === 'android') {
    return { supported: true, reason: 'Tauri Android split-per-abi APK' };
  }
  if (platform === 'harmony') {
    return { supported: true, reason: 'DevEco hvigor + ohos-rs NAPI HAP' };
  }
  if (platform === 'ios') {
    if (arch !== 'arm64') return { supported: false, reason: 'iOS 仅 arm64' };
    return { supported: true, reason: '无 macOS/Xcode 路线：WSL 内开源 Swift + 社区 iPhoneOS SDK + ld64.lld，产未签名未加密 IPA' };
  }
  return { supported: false, reason: `未知平台: ${platform}` };
}

/** 构造产物文件名（不含 release/ 前缀）。 */
export function artifactName(platform, arch, type, version) {
  const def = PLATFORMS[platform];
  if (!def) throw new Error(`未知平台: ${platform}`);
  const suffix = def.suffix[type];
  if (!suffix) throw new Error(`未知包类型: ${platform}/${type}`);
  const tag = platform === 'harmony' ? 'harmony_all' : `${platform === 'wincompat' ? 'wincompat' : platform}_${arch}`;
  const sep = platform === 'android' ? '' : '_';
  return `hiwara_${version}_${tag}${sep}${suffix}`;
}

/** 按筛选条件展开完整矩阵，保留不支持组合以便打印跳过原因。 */
export function expandMatrix({ platforms, archs, types, version }) {
  const items = [];
  for (const platform of platforms) {
    const def = PLATFORMS[platform];
    if (!def) continue;
    for (const arch of def.archs) {
      if (archs.length && !archs.includes(arch) && !archs.includes('all')) continue;
      for (const type of def.types) {
        if (types.length && !types.includes(type) && !types.includes('all')) continue;
        const state = checkCombination(platform, arch, type);
        items.push({
          platform,
          arch,
          type,
          artifact: artifactName(platform, arch, type, version),
          supported: state.supported,
          reason: state.reason,
        });
      }
    }
  }
  return items;
}
