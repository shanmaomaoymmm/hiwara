#!/usr/bin/env bash
# Build an unsigned, unencrypted iOS arm64 IPA on Linux / WSL without macOS or Xcode.
#
# Pipeline (mirrors scripts/macos/build.sh in spirit, but uses the open-source
# Swift 5.8.1 Linux toolchain + community iPhoneOS SDK):
#   1. Rust  aarch64-apple-ios staticlib (tauri/custom-protocol, embedded dist/)
#   2. Swift static libraries: SwiftRs, Tauri iOS API, all Tauri plugins
#   3. ld64.lld link -> arm64 Mach-O MH_EXECUTE (platform iOS, min 15.0)
#   4. Payload/<App>.app + Info.plist -> zip IPA (unsigned, no DRM/encryption)
#
# Usage:  scripts/ios/build.sh [--skip-rust] [--skip-bootstrap]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
IOS_HOME="${HIWARA_IOS_HOME:-$HOME/.local/opt/ios}"
SWIFT58="$IOS_HOME/swift58/usr/bin"
SDK="$IOS_HOME/sdk/iPhoneOS16.5.sdk"
SHIMS="$IOS_HOME/shims"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

SKIP_RUST=0
SKIP_BOOTSTRAP=0
for arg in "$@"; do
  case "$arg" in
    --skip-rust) SKIP_RUST=1 ;;
    --skip-bootstrap) SKIP_BOOTSTRAP=1 ;;
    *) echo "未知参数: $arg" >&2; exit 1 ;;
  esac
done

if [ "$SKIP_BOOTSTRAP" -eq 0 ] || [ ! -x "$SWIFT58/swiftc" ] || [ ! -f "$SDK/usr/include/os/object.h" ]; then
  bash "$SCRIPT_DIR/bootstrap.sh"
fi

export LD_LIBRARY_PATH="$IOS_HOME/lib:$IOS_HOME/swift58/usr/lib/swift/linux${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
if [ -d "$HOME/.cargo/bin" ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi
export PATH="$SHIMS:$SWIFT58:$PATH"
export SDKROOT="$SDK"
export IPHONEOS_DEPLOYMENT_TARGET=15.0
export CARGO_HTTP_MULTIPLEXING=false
export CC_aarch64_apple_ios="$SHIMS/apple-ios-clang.sh"
export CXX_aarch64_apple_ios="$SHIMS/apple-ios-clang.sh"
export AR_aarch64_apple_ios="$SWIFT58/llvm-ar"
export CARGO_TARGET_AARCH64_APPLE_IOS_LINKER="$SWIFT58/ld64.lld"

# Read metadata from tauri.conf.json
eval "$(python3 - "$ROOT/src-tauri/tauri.conf.json" <<'PY'
import json, sys, shlex
c = json.load(open(sys.argv[1], encoding="utf-8"))
print("APP_NAME=" + shlex.quote(c["productName"]))
print("BUNDLE_ID=" + shlex.quote(c["identifier"]))
print("VERSION=" + shlex.quote(c["version"]))
print("IOS_MIN=" + shlex.quote(c["bundle"].get("ios", {}).get("minimumSystemVersion", "15.0")))
PY
)"
export IPHONEOS_DEPLOYMENT_TARGET="$IOS_MIN"

if [ ! -f "$ROOT/dist/index.html" ]; then
  echo "[ios] 缺少前端产物 dist/index.html，请先在项目根目录运行 npm run build" >&2
  exit 1
fi

WORK="${HIWARA_IOS_WORK:-$HOME/.local/opt/ios/build}"
rm -rf "$WORK"
mkdir -p "$WORK/libs" "$WORK/mods" "$WORK/cache" "$WORK/Payload/$APP_NAME.app"
OUT="$ROOT/release/hiwara_${VERSION}_ios_arm64_unsigned.ipa"
mkdir -p "$ROOT/release"

# 1. Rust staticlib (embeds dist/ + custom protocol assets)
RUST_LIB="$ROOT/src-tauri/target/aarch64-apple-ios/release/libhiwara_lib.a"
if [ "$SKIP_RUST" -eq 0 ]; then
  echo "[ios] 编译 Rust staticlib (aarch64-apple-ios)..."
  (cd "$ROOT/src-tauri" && cargo rustc --release --target aarch64-apple-ios \
    -p hiwara --lib --crate-type staticlib --features tauri/custom-protocol)
fi
[ -s "$RUST_LIB" ] || { echo "[ios] 缺少 Rust 静态库: $RUST_LIB" >&2; exit 1; }

# Locate cargo registry sources and versions from Cargo.lock
REG="$(find "${CARGO_HOME:-$HOME/.cargo}/registry/src" -mindepth 2 -maxdepth 2 -type d -name 'tauri-[0-9]*' -print -quit | xargs -r dirname)"
[ -n "$REG" ] || { echo "[ios] 未找到 cargo registry 源码目录" >&2; exit 1; }
crate_dir() {
  local ver
  ver="$(python3 - "$ROOT/src-tauri/Cargo.lock" "$1" <<'PY'
import sys, re
s = open(sys.argv[1], encoding="utf-8").read()
m = re.search(r'\[\[package\]\]\nname = "' + re.escape(sys.argv[2]) + r'"\nversion = "([^"]+)"', s)
print(m.group(1) if m else "")
PY
)"
  [ -n "$ver" ] || { echo "[ios] Cargo.lock 中缺少 crate: $1" >&2; exit 1; }
  echo "$REG/$1-$ver"
}
TAURI_CRATE="$(crate_dir tauri)"
DIALOG_CRATE="$(crate_dir tauri-plugin-dialog)"
NOTIFICATION_CRATE="$(crate_dir tauri-plugin-notification)"
OPENER_CRATE="$(crate_dir tauri-plugin-opener)"

SWIFTC="$SWIFT58/swiftc -target arm64-apple-ios$IOS_MIN -sdk $SDK -resource-dir $SDK/usr/lib/swift -module-cache-path $WORK/cache -swift-version 5 -I $WORK/mods"
build_swift() {
  local mod="$1" out="$2"; shift 2
  echo "[ios] Swift 静态库: $mod"
  $SWIFTC -emit-library -static -emit-module -module-name "$mod" \
    -emit-module-path "$WORK/mods/$mod.swiftmodule" -o "$WORK/libs/lib$out.a" "$@" 2>&1 | grep -a "error:" | head -40 || true
  [ -s "$WORK/libs/lib$out.a" ] || { echo "[ios] Swift 编译失败: $mod" >&2; exit 1; }
}

build_swift SwiftRs SwiftRs "$IOS_HOME/swift-rs/lib.swift"

# Tauri iOS runtime API: replace os.log (unavailable on Linux cross SDK) with NSLog
cp -R "$TAURI_CRATE/mobile/ios-api/Sources/Tauri" "$WORK/TauriPatched"
python3 - "$WORK/TauriPatched" <<'PY'
import pathlib, sys
for p in pathlib.Path(sys.argv[1]).rglob("*.swift"):
    s = p.read_text().replace("import os.log\n", "")
    if p.name == "Logger.swift":
        for k, v in [("default", "0"), ("debug", "1"), ("info", "2"), ("error", "3")]:
            s = s.replace("OSLogType." + k, v)
        s = s.replace("type: OSLogType", "type: Int")
        s = s.replace(
            'let log = OSLog(subsystem: Bundle.main.bundleIdentifier ?? "-", category: category)\n'
            '      os_log("%{public}@", log: log, type: type, String(message.prefix(4068)))',
            'NSLog("[%@] %@", category, String(message.prefix(4068)))',
        )
    p.write_text(s)
PY
build_swift Tauri TauriSwift $(find "$WORK/TauriPatched" -name '*.swift' | sort)

for spec in \
  "DevicePlugin:$ROOT/tauri-plugin-device/ios/Sources" \
  "MWebviewPlugin:$ROOT/tauri-plugin-mwebview/ios/Sources" \
  "DialogPlugin:$DIALOG_CRATE/ios/Sources" \
  "NotificationPlugin:$NOTIFICATION_CRATE/ios/Sources" \
  "OpenerPlugin:$OPENER_CRATE/ios/Sources"; do
  mod="${spec%%:*}"; src="${spec#*:}"
  [ -d "$src" ] || { echo "[ios] 缺少插件源: $src" >&2; exit 1; }
  build_swift "$mod" "$mod" $(find "$src" -name '*.swift' | grep -v '/Tests/' | sort)
done

# 2. main.mm + compatibility-library force-load stub
cat > "$WORK/main.mm" <<'EOF'
extern "C" void start_app();
int main(int argc, char* argv[]) {
    start_app();
    return 0;
}
EOF
$SWIFT58/clang++ -target "arm64-apple-ios$IOS_MIN" -isysroot "$SDK" -c "$WORK/main.mm" -o "$WORK/main.o"
mkdir -p "$WORK/stubs"
cat > "$WORK/stub.s" <<'EOF'
.globl __swift_FORCE_LOAD_$_swiftCompatibility56
__swift_FORCE_LOAD_$_swiftCompatibility56:
EOF
$SWIFT58/clang -target "arm64-apple-ios$IOS_MIN" -isysroot "$SDK" -c "$WORK/stub.s" -o "$WORK/stub.o"
"$SWIFT58/llvm-ar" qc "$WORK/stubs/libswiftCompatibility56.a" "$WORK/stub.o"

# 3. Link arm64 Mach-O
echo "[ios] 链接 Mach-O 可执行文件..."
BIN="$WORK/Payload/$APP_NAME.app/$APP_NAME"
$SWIFT58/ld64.lld -arch arm64 -platform_version ios "$IOS_MIN" 16.4 -syslibroot "$SDK" \
  -o "$BIN" "$WORK/main.o" \
  -L "$WORK/libs" -L "$WORK/stubs" \
  -L "$ROOT/src-tauri/target/aarch64-apple-ios/release" -L "$SDK/usr/lib/swift" \
  -lhiwara_lib -lSwiftRs -lTauriSwift -lDevicePlugin -lMWebviewPlugin \
  -lDialogPlugin -lNotificationPlugin -lOpenerPlugin \
  -framework UIKit -framework WebKit -framework Foundation -framework Security \
  -framework CoreGraphics -framework QuartzCore -framework Metal -framework MetalKit \
  -lSystem -lobjc -lc++ -lswiftCore -lswiftDispatch -lswiftFoundation \
  -lswiftObjectiveC -lswiftDarwin -lswiftCoreFoundation -lswift_Concurrency \
  -lswift_StringProcessing -lswiftSwiftOnoneSupport -lswiftUIKit -lswiftCoreGraphics
chmod 755 "$BIN"

python3 - "$BIN" <<'PY'
import struct, sys
d = open(sys.argv[1], "rb").read()
magic, cputype, cpusub, filetype, ncmds = struct.unpack("<IIIII", d[:20])
assert magic == 0xfeedfacf and cputype == 16777228 and filetype == 2, "not an arm64 Mach-O executable"
off = 32
ok = False
for _ in range(ncmds):
    cmd, sz = struct.unpack("<II", d[off:off + 8])
    if cmd == 0x32:
        plat, minos, sdk, _ = struct.unpack("<IIII", d[off + 8:off + 24])
        assert plat == 2, f"unexpected platform {plat}"
        ok = True
    off += sz
assert ok, "LC_BUILD_VERSION missing"
print("[ios] Mach-O 校验通过: arm64 iOS MH_EXECUTE")
PY

# 4. App icons + Info.plist + unsigned IPA
# 无 Xcode 时无法生成 Assets.car，直接使用 Tauri 生成的标准 AppIcon-*.png
# 并通过 CFBundleIcons / CFBundleIcons~ipad 声明（iOS 按实际 PNG 尺寸匹配）。
python3 - "$ROOT/src-tauri/Info.ios.plist" "$ROOT/src-tauri/icons/ios" \
  "$WORK/Payload/$APP_NAME.app" "$APP_NAME" "$BUNDLE_ID" "$VERSION" "$IOS_MIN" <<'PY'
import os, plistlib, shutil, sys
extra_path, icon_dir, app_dir, name, bundle_id, version, min_os = sys.argv[1:8]
extra = plistlib.loads(open(extra_path, "rb").read())
icon_files = sorted(
    f for f in os.listdir(icon_dir)
    if f.startswith("AppIcon-") and f.endswith(".png") and not f.endswith("@2x-1.png")
)
assert icon_files, "缺少 iOS 图标目录: " + icon_dir
for f in icon_files:
    shutil.copy2(os.path.join(icon_dir, f), os.path.join(app_dir, f))
icons = {"CFBundlePrimaryIcon": {"CFBundleIconFiles": icon_files}}
info = {
    "CFBundleDevelopmentRegion": "en",
    "CFBundleDisplayName": name,
    "CFBundleExecutable": name,
    "CFBundleIdentifier": bundle_id,
    "CFBundleIconFile": "AppIcon-60x60@2x.png",
    "CFBundleIcons": icons,
    "CFBundleIcons~ipad": {
        "CFBundlePrimaryIcon": {"CFBundleIconFiles": icon_files}
    },
    "CFBundleInfoDictionaryVersion": "6.0",
    "CFBundleName": name,
    "CFBundlePackageType": "APPL",
    "CFBundleShortVersionString": version,
    "CFBundleVersion": version,
    "CFBundleSupportedPlatforms": ["iPhoneOS"],
    "LSRequiresIPhoneOS": True,
    "MinimumOSVersion": min_os,
    "UIDeviceFamily": [1, 2],
    "UIRequiredDeviceCapabilities": ["arm64"],
    "UISupportedInterfaceOrientations": [
        "UIInterfaceOrientationPortrait",
        "UIInterfaceOrientationLandscapeLeft",
        "UIInterfaceOrientationLandscapeRight",
    ],
    "UISupportedInterfaceOrientations~ipad": [
        "UIInterfaceOrientationPortrait",
        "UIInterfaceOrientationPortraitUpsideDown",
        "UIInterfaceOrientationLandscapeLeft",
        "UIInterfaceOrientationLandscapeRight",
    ],
}
info.update(extra)
open(os.path.join(app_dir, "Info.plist"), "wb").write(plistlib.dumps(info))
print("[ios] 已内置 %d 个 AppIcon PNG" % len(icon_files))
PY
[ -f "$WORK/Payload/$APP_NAME.app/AppIcon-60x60@3x.png" ] || { echo "[ios] 缺少主屏幕图标" >&2; exit 1; }

python3 - "$WORK" "$OUT" <<'PY'
import os, sys, zipfile
work, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
    for root, _, files in os.walk(os.path.join(work, "Payload")):
        for f in sorted(files):
            p = os.path.join(root, f)
            zi = zipfile.ZipInfo(os.path.relpath(p, work))
            st = os.stat(p)
            zi.external_attr = (st.st_mode & 0xFFFF) << 16
            zi.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(zi, open(p, "rb").read())
print("[ios] IPA: %s (%.2f MiB)" % (out, os.path.getsize(out) / 1048576))
PY
