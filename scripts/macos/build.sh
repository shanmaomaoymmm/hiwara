#!/usr/bin/env bash
# hiwara macOS 交叉打包（纯 Linux 容器内运行，不依赖 macOS / Apple ID）
# 用法：bash scripts/macos/build.sh [--arch x86_64|aarch64|universal|all] [--type dmg|zip|all] [--out release]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
STAGE="A"
trap 'printf "[FAIL] 阶段%s 命令失败（exit %s，行 %s）：%s\n" "$STAGE" "$?" "$LINENO" "$BASH_COMMAND" >&2' ERR

log() { printf '[hiwara-macos] %s\n' "$*"; }
die() { printf '[FAIL] 阶段%s %s\n' "$STAGE" "$*" >&2; exit 1; }
ok() { printf '[OK] 阶段%s %s\n' "$STAGE" "$*"; }
need() { command -v "$1" >/dev/null 2>&1 || die "缺少命令: $1"; }

ARCHS=()
TYPE="dmg"
OUT_DIR="release"
DEPLOY="11.0"
SDKPATH="${SDKROOT:-/opt/MacOSX11.3.sdk}"

while [ $# -gt 0 ]; do
  case "$1" in
    --arch) shift; IFS=',' read -r -a parts <<< "$1"; ARCHS+=("${parts[@]}") ;;
    --type) shift; TYPE="$1" ;;
    --out) shift; OUT_DIR="$1" ;;
    --deployment-target) shift; DEPLOY="$1" ;;
    --sdk) shift; SDKPATH="$1" ;;
    -h|--help) sed -n '2,4p' "$0"; exit 0 ;;
    *) die "未知参数: $1" ;;
  esac
  shift
done
[ "${#ARCHS[@]}" -gt 0 ] || ARCHS=(universal)
case "$TYPE" in dmg|zip|all) ;; *) die "--type 只能是 dmg / zip / all" ;; esac
case "$OUT_DIR" in /*) ;; *) OUT_DIR="$(cd "$ROOT" && mkdir -p "$OUT_DIR" && cd "$OUT_DIR" && pwd -P)" ;; esac

# ---------------------------------------------------------------- 阶段 A
STAGE="A"
log "环境与配置检查"
need python3; need zig; need cargo-zigbuild; need rcodesign; need zip
[ -d "$SDKPATH" ] || die "macOS SDK 不存在: $SDKPATH"
export SDKROOT="$SDKPATH"
export MACOSX_DEPLOYMENT_TARGET="$DEPLOY"

eval "$(python3 - "$ROOT/src-tauri/tauri.conf.json" "$ROOT/package.json" <<'PY'
import json, sys
c = json.load(open(sys.argv[1], encoding='utf-8'))
p = json.load(open(sys.argv[2], encoding='utf-8'))
def q(v):
    return "'" + str(v).replace("'", "'\\''") + "'"
print("APP_NAME=" + q(c['productName']))
print("IDENTIFIER=" + q(c['identifier']))
print("VERSION=" + q(p['version']))
PY
)"
BUNDLE_NAME="$APP_NAME"
FRONTEND="$ROOT/dist"
[ -f "$FRONTEND/index.html" ] || die "前端产物缺失: $FRONTEND/index.html"
[ -f "$ROOT/src-tauri/icons/icon.icns" ] || die "缺少 icon.icns"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
ok "配置: $APP_NAME $VERSION ($IDENTIFIER)，SDK=$SDKPATH"

# ---------------------------------------------------------------- 阶段 B
STAGE="B"
log "前端产物就绪: $FRONTEND"

# ---------------------------------------------------------------- 阶段 C
STAGE="C"
build_one() {
  local triple="$1"
  local exe="$WORK/$triple/hiwara"
  mkdir -p "$WORK/$triple"
  local args=()
  case "$triple" in
    x86_64-*) args+=(--config "target.x86_64-apple-darwin.rustflags=['-C','link-arg=-Wl,-headerpad,4096']") ;;
  esac
  log "cargo zigbuild --release --target $triple --features tauri/custom-protocol" >&2
  (cd "$ROOT/src-tauri" && SDKROOT="$SDKPATH" MACOSX_DEPLOYMENT_TARGET="$DEPLOY" \
    cargo zigbuild --release --target "$triple" -p hiwara \
    --features tauri/custom-protocol "${args[@]}")
  local src="$ROOT/src-tauri/target/$triple/release/hiwara"
  [ -f "$src" ] || die "未找到交叉编译产物: $src"
  cp "$src" "$exe"
  chmod 755 "$exe"
  local desc
  desc="$(file -b "$exe")"
  case "$triple" in
    aarch64*) printf '%s' "$desc" | grep -q 'arm64' || die "$exe 不是 arm64 Mach-O: $desc" ;;
    x86_64*) printf '%s' "$desc" | grep -q 'x86_64' || die "$exe 不是 x86_64 Mach-O: $desc" ;;
  esac
  printf '%s' "$exe"
}

make_plist() {
  python3 - "$1" "$APP_NAME" "$IDENTIFIER" "$VERSION" "$DEPLOY" <<'PY'
import plistlib, sys
path, name, ident, version, deploy = sys.argv[1:6]
data = {
    'CFBundleDevelopmentRegion': 'en',
    'CFBundleExecutable': 'hiwara',
    'CFBundleIdentifier': ident,
    'CFBundleInfoDictionaryVersion': '6.0',
    'CFBundleName': name,
    'CFBundlePackageType': 'APPL',
    'CFBundleShortVersionString': version,
    'CFBundleVersion': '1',
    'CFBundleIconFile': 'icon.icns',
    'LSMinimumSystemVersion': deploy,
    'NSHighResolutionCapable': True,
}
with open(path, 'wb') as f:
    plistlib.dump(data, f)
PY
}

assemble_app() {
  local label="$1" exe="$2"
  [ -s "$exe" ] || die "主二进制缺失或为空: $exe"
  local app="$WORK/$label/$BUNDLE_NAME.app"
  rm -rf "$WORK/$label"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/fonts"
  cp "$exe" "$app/Contents/MacOS/hiwara"
  cp "$ROOT/src-tauri/icons/icon.icns" "$app/Contents/Resources/icon.icns"
  cp -R "$ROOT/public/fonts/." "$app/Contents/Resources/fonts/"
  printf 'APPL????' > "$app/Contents/PkgInfo"
  make_plist "$app/Contents/Info.plist"
  printf '%s' "$app"
}

NEED_X=0; NEED_A=0; NEED_U=0
for a in "${ARCHS[@]}"; do
  case "$a" in
    x86_64|x64) NEED_X=1 ;;
    aarch64|arm64) NEED_A=1 ;;
    universal|all) NEED_X=1; NEED_A=1; NEED_U=1 ;;
    *) die "未知架构: $a" ;;
  esac
done
X_APP=""; A_APP=""; U_APP=""
[ "$NEED_X" -eq 1 ] && X_APP="$(assemble_app x86_64 "$(build_one x86_64-apple-darwin)")"
[ "$NEED_A" -eq 1 ] && A_APP="$(assemble_app aarch64 "$(build_one aarch64-apple-darwin)")"
ok "后端交叉编译与 .app 组装完成"

# ---------------------------------------------------------------- 阶段 E
STAGE="E"
if [ "$NEED_U" -eq 1 ]; then
  log "合并 universal Mach-O"
  mkdir -p "$WORK/universal"
  U_APP="$(assemble_app universal "$X_APP/Contents/MacOS/hiwara")"
  rcodesign macho-universal-create \
    --output "$U_APP/Contents/MacOS/hiwara" \
    "$X_APP/Contents/MacOS/hiwara" "$A_APP/Contents/MacOS/hiwara"
  chmod 755 "$U_APP/Contents/MacOS/hiwara"
  ok "universal 合并完成"
fi

# ---------------------------------------------------------------- 阶段 F
STAGE="F"
sign_app() {
  rcodesign sign "$1" || die "ad-hoc 签名失败: $1"
  rcodesign validate-signature "$1" >/dev/null 2>&1 || true
}
for app in "$X_APP" "$A_APP" "$U_APP"; do
  [ -n "$app" ] && sign_app "$app"
done
ok "ad-hoc 签名完成"

# ---------------------------------------------------------------- 阶段 G
STAGE="G"
make_dmg() {
  local app="$1" label="$2" out="$OUT_DIR/hiwara_${VERSION}_mac_${label}.dmg"
  if command -v zapp >/dev/null 2>&1; then
    log "zapp 生成 DMG: $out"
    if zapp dmg --no-config --app "$app" --title "$BUNDLE_NAME" \
         --icon "$ROOT/src-tauri/icons/icon.icns" --out "$out" --no-sign --no-notarize; then
      [ -f "$out" ] && return 0
    fi
  fi
  if command -v genisoimage >/dev/null 2>&1; then
    log "genisoimage 生成 DMG: $out"
    local stage="$WORK/dmg-$label"
    mkdir -p "$stage"
    cp -R "$app" "$stage/"
    ln -s /Applications "$stage/Applications"
    genisoimage -V "$BUNDLE_NAME" -D -R -apple -no-pad \
      -o "$out" "$stage" && return 0
  fi
  return 1
}
make_zip() {
  local app="$1" label="$2" out="$OUT_DIR/hiwara_${VERSION}_mac_${label}.zip"
  log "zip 生成 .app.zip: $out"
  (cd "$(dirname "$app")" && zip -qry "$out" "$BUNDLE_NAME.app")
}

emit_one() {
  local app="$1" label="$2"
  case "$TYPE" in
    dmg) make_dmg "$app" "$label" || { log "DMG 失败，降级为 zip"; make_zip "$app" "$label"; } ;;
    zip) make_zip "$app" "$label" ;;
    all) make_dmg "$app" "$label" || make_zip "$app" "$label"; make_zip "$app" "$label" ;;
  esac
}
[ -n "$X_APP" ] && emit_one "$X_APP" x64
[ -n "$A_APP" ] && emit_one "$A_APP" arm64
[ -n "$U_APP" ] && emit_one "$U_APP" universal
ok "封装完成，产物目录: $OUT_DIR"
ls -lh "$OUT_DIR"
