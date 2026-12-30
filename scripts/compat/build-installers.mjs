/**
 * 兼容版（XP/Vista/Win7）NSIS .exe / WiX .msi 安装器生成。
 *
 * 输入为 scripts/compat/build-compat.mjs 组装好的 stage 目录，输出：
 *   release/hiwara_<version>_wincompat_<arch>_setup.exe
 *   release/hiwara_<version>_wincompat_<arch>_setup.msi
 *
 * 工具缺失（未安装 NSIS / WiX）时打印提示并跳过对应格式，不阻断便携版构建。
 * 可通过 HIWARA_NSIS_DIR / HIWARA_WIX_DIR 指定工具目录。
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

function log(msg) { console.log(`[hiwara-compat-installer] ${msg}`); }

function findTool(envVar, candidates, exeName) {
  const roots = [process.env[envVar], ...candidates].filter(Boolean);
  for (const root of roots) {
    const direct = path.join(root, exeName);
    if (fs.existsSync(direct)) return direct;
    const nested = path.join(root, 'bin', exeName);
    if (fs.existsSync(nested)) return nested;
  }
  return null;
}

const localAppData = process.env.LOCALAPPDATA || path.join(process.env.USERPROFILE || '', 'AppData', 'Local');

function findNsis() {
  return findTool('HIWARA_NSIS_DIR', [
    path.join(localAppData, 'tauri', 'NSIS', 'Bin'),
    path.join(localAppData, 'tauri', 'NSIS'),
    'C:\\Program Files (x86)\\NSIS',
    'C:\\Program Files\\NSIS',
  ], 'makensis.exe');
}

function findWix() {
  const candle = findTool('HIWARA_WIX_DIR', [
    path.join(localAppData, 'tauri', 'WixTools314'),
    'C:\\Program Files (x86)\\WiX Toolset v3.14',
    'C:\\Program Files (x86)\\WiX Toolset v3.11',
  ], 'candle.exe');
  const light = candle ? path.join(path.dirname(candle), 'light.exe') : null;
  const heat = candle ? path.join(path.dirname(candle), 'heat.exe') : null;
  return candle && light && heat && fs.existsSync(light) && fs.existsSync(heat)
    ? { candle, light, heat } : null;
}

function run(cmd, args, opts = {}) {
  execFileSync(cmd, args, { stdio: 'inherit', shell: false, ...opts });
}

/** 生成 NSIS 安装脚本（兼容 XP 的 NSIS 3.x Unicode/ANSI 均可）。 */
export function buildNsisInstaller({ stage, arch, version, out }) {
  const makensis = findNsis();
  if (!makensis) {
    log('未找到 makensis.exe，跳过 setup.exe（可设置 HIWARA_NSIS_DIR）');
    return false;
  }
  const work = path.join(stage, '..', `compat-nsis-${arch}`);
  fs.rmSync(work, { recursive: true, force: true });
  fs.mkdirSync(work, { recursive: true });
  const script = path.join(work, 'installer.nsis');
  const stageEsc = stage.replace(/\\/g, '/');
  const outEsc = out.replace(/\\/g, '/');
  // 32 位应用统一安装到 Program Files (x86)，兼容 XP/Vista/Win7
  const lines = [
    'Unicode true',
    '!include "MUI2.nsh"',
    'Name "Hiwara Compat"',
    `OutFile "${outEsc}"`,
    'InstallDir "$PROGRAMFILES32\\Hiwara"',
    'RequestExecutionLevel admin',
    'ShowInstDetails show',
    '!insertmacro MUI_PAGE_WELCOME',
    '!insertmacro MUI_PAGE_DIRECTORY',
    '!insertmacro MUI_PAGE_INSTFILES',
    '!insertmacro MUI_PAGE_FINISH',
    '!insertmacro MUI_UNPAGE_CONFIRM',
    '!insertmacro MUI_UNPAGE_INSTFILES',
    '!insertmacro MUI_LANGUAGE "SimpChinese"',
    'Section "Install"',
    '  SetOutPath "$INSTDIR"',
    `  File /r "${stageEsc}\\*"`,
    '  WriteUninstaller "$INSTDIR\\uninstall.exe"',
    '  CreateDirectory "$SMPROGRAMS\\Hiwara"',
    '  CreateShortcut "$SMPROGRAMS\\Hiwara\\Hiwara.lnk" "$INSTDIR\\hiwara-desktop.exe"',
    '  CreateShortcut "$DESKTOP\\Hiwara.lnk" "$INSTDIR\\hiwara-desktop.exe"',
    '  WriteRegStr HKLM "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HiwaraCompat" "DisplayName" "Hiwara Compat"',
    '  WriteRegStr HKLM "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HiwaraCompat" "UninstallString" "$INSTDIR\\uninstall.exe"',
    '  WriteRegStr HKLM "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HiwaraCompat" "DisplayVersion" "' + version + '"',
    'SectionEnd',
    'Section "Uninstall"',
    '  Delete "$SMPROGRAMS\\Hiwara\\Hiwara.lnk"',
    '  RMDir "$SMPROGRAMS\\Hiwara"',
    '  Delete "$DESKTOP\\Hiwara.lnk"',
    '  DeleteRegKey HKLM "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\HiwaraCompat"',
    '  RMDir /r "$INSTDIR"',
    'SectionEnd',
  ];
  fs.writeFileSync(script, lines.join('\r\n') + '\r\n', 'utf8');
  log(`生成 NSIS 安装器: ${out}`);
  run(makensis, [script]);
  fs.rmSync(work, { recursive: true, force: true });
  return fs.existsSync(out);
}

/** 生成 WiX 3 MSI（用 heat 收集 stage 文件树）。 */
export function buildMsiInstaller({ stage, arch, version, out }) {
  const wix = findWix();
  if (!wix) {
    log('未找到 WiX 3 (candle/light/heat)，跳过 setup.msi（可设置 HIWARA_WIX_DIR）');
    return false;
  }
  const work = path.join(stage, '..', `compat-msi-${arch}`);
  fs.rmSync(work, { recursive: true, force: true });
  fs.mkdirSync(work, { recursive: true });
  // 每个架构固定 UpgradeCode，保证同架构升级不冲突
  const upgradeCode = arch === 'x64'
    ? 'A1B2C3D4-5E6F-4700-9A88-111122223333'
    : 'A1B2C3D4-5E6F-4700-9A88-444455556666';
  const main = path.join(work, 'main.wxs');
  fs.writeFileSync(main, `<?xml version="1.0" encoding="UTF-8"?>
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
  <Product Id="*" Name="Hiwara Compat" Language="2052" Version="${version}"
           Manufacturer="Hiwara" UpgradeCode="${upgradeCode}">
    <Package InstallerVersion="200" Compressed="yes" InstallScope="perMachine" />
    <MajorUpgrade DowngradeErrorMessage="A newer version is already installed." />
    <MediaTemplate EmbedCab="yes" />
    <Directory Id="TARGETDIR" Name="SourceDir">
      <Directory Id="ProgramFilesFolder">
        <Directory Id="INSTALLFOLDER" Name="Hiwara" />
      </Directory>
      <Directory Id="ProgramMenuFolder">
        <Directory Id="ApplicationProgramsFolder" Name="Hiwara" />
      </Directory>
      <Directory Id="DesktopFolder" Name="Desktop" />
    </Directory>
    <Feature Id="MainFeature" Title="Hiwara Compat" Level="1">
      <ComponentGroupRef Id="StageFiles" />
      <ComponentRef Id="AppShortcut" />
      <ComponentRef Id="DesktopShortcut" />
    </Feature>
    <DirectoryRef Id="ApplicationProgramsFolder">
      <Component Id="AppShortcut" Guid="*">
        <Shortcut Id="StartMenuShortcut" Name="Hiwara" Description="Hiwara Compat"
                  Target="[INSTALLFOLDER]hiwara-desktop.exe" WorkingDirectory="INSTALLFOLDER" />
        <RemoveFolder Id="RemovePrograms" On="uninstall" />
        <RegistryValue Root="HKCU" Key="Software\\Hiwara\\Compat" Name="startmenu" Type="integer" Value="1" KeyPath="yes" />
      </Component>
    </DirectoryRef>
    <DirectoryRef Id="DesktopFolder">
      <Component Id="DesktopShortcut" Guid="*">
        <Shortcut Id="DesktopShortcutFile" Name="Hiwara" Description="Hiwara Compat"
                  Target="[INSTALLFOLDER]hiwara-desktop.exe" WorkingDirectory="INSTALLFOLDER" />
        <RegistryValue Root="HKCU" Key="Software\\Hiwara\\Compat" Name="desktop" Type="integer" Value="1" KeyPath="yes" />
      </Component>
    </DirectoryRef>
  </Product>
</Wix>
`, 'utf8');

  const harvest = path.join(work, 'harvest.wxs');
  log(`收集兼容版文件树: ${stage}`);
  run(wix.heat, ['dir', stage, '-cg', 'StageFiles', '-dr', 'INSTALLFOLDER',
    '-gg', '-sfrag', '-srd', '-sreg', '-sw', '-var', 'var.StageDir', '-out', harvest]);

  log(`生成 MSI 安装器: ${out}`);
  run(wix.candle, ['-dStageDir=' + stage, '-out', work + path.sep, main, harvest]);
  run(wix.light, ['-spdb', '-out', out, path.join(work, 'main.wixobj'), path.join(work, 'harvest.wixobj')]);
  fs.rmSync(work, { recursive: true, force: true });
  return fs.existsSync(out);
}
