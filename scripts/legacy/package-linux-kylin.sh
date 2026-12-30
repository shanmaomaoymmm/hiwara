#!/usr/bin/env bash
# Hiwara 银河麒麟 V10 SP1（x86_64, glibc 2.31）自包含便携包组装脚本。
#
# 参考 bilibili-download 的 Linux 便携入口方案：
#   - 包内携带 Debian 13 的动态加载器与完整运行依赖闭包（lib/、webkit/、share/、etc/），
#     不依赖宿主 glibc / GTK / WebKitGTK / GStreamer；
#   - 入口脚本用包内加载器启动主 ELF，并把 WebKit*Process 包装为同样走包内加载器，
#     绕开老系统 glibc < 2.34 的 GLIBC_PRIVATE / GLIBC_2.35 冲突；
#   - 入口设置 GST_PLUGIN_PATH / GSETTINGS_SCHEMA_DIR / XDG_DATA_DIRS / SSL_CERT_FILE / GST_REGISTRY，
#     并在首次运行时幂等包装 WebKit helper。
#
# 运行时来源：
#   1. --runtime <目录> 指定已收集好的自包含运行时（含 lib/ webkit/ share/ etc/）；
#   2. 未指定时从 bilibili-download 已发布的 linux_amd64_portable.tar.gz 中提取运行时，
#      剔除其自身主程序与 CLI，仅复用与 Tauri v2/WebKitGTK 4.1 一致的系统依赖闭包。
#
# 用法：
#   bash scripts/package-linux-kylin.sh [--bin <hiwara ELF>] [--runtime <dir>] [--out <name>]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$ROOT/src-tauri/tauri.conf.json" | head -1)"
BIN="$ROOT/src-tauri/target/release/hiwara"
RUNTIME=""
OUT="$ROOT/release/hiwara_${VERSION}_linux_x64_kylin_portable.tar.gz"
REF_TGZ="${HIWARA_REF_TGZ:-/c/Users/Qisato/Desktop/Code/bilibili-download/releases/bili-dl_0.1.1_linux_amd64_portable.tar.gz}"

while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN="$(realpath "$2")"; shift 2 ;;
    --runtime) RUNTIME="$(realpath "$2")"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    -h|--help) sed -n '2,24p' "$0"; exit 0 ;;
    *) echo "未知参数: $1" >&2; exit 1 ;;
  esac
done

log() { printf '[hiwara-kylin] %s\n' "$*"; }
die() { printf '[hiwara-kylin] 错误: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "缺少命令: $1"; }
need tar; need cp; need patchelf; need readelf

[ -f "$BIN" ] || die "缺少 Hiwara Linux ELF: $BIN（请先 cargo build --release）"
readelf -h "$BIN" | grep -q 'Machine:.*Advanced Micro Devices X86-64' || die "不是 x86_64 ELF: $BIN"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

if [ -n "$RUNTIME" ]; then
  [ -d "$RUNTIME/lib" ] && [ -d "$RUNTIME/webkit" ] || die "运行时目录缺少 lib/ 或 webkit/: $RUNTIME"
  cp -a "$RUNTIME/." "$STAGE/"
else
  [ -f "$REF_TGZ" ] || die "找不到参考便携包 $REF_TGZ，请用 --runtime 指定运行时目录"
  log "从参考项目便携包提取自包含运行时（仅 lib / webkit / share / etc）"
  tar -xzf "$REF_TGZ" -C "$STAGE" \
    bilidler/lib bilidler/webkit bilidler/share bilidler/etc \
    bilidler/portable-launch.sh
  mv "$STAGE/bilidler"/* "$STAGE/"
  rmdir "$STAGE/bilidler"
fi

# 主程序：带 $ORIGIN/lib 的 DT_RPATH（不能改 INTERP，内核不展开 $ORIGIN）。
cp -fL "$BIN" "$STAGE/hiwara.bin"
chmod 755 "$STAGE/hiwara.bin"
patchelf --force-rpath --set-rpath '$ORIGIN/lib' "$STAGE/hiwara.bin"
readelf -d "$STAGE/hiwara.bin" | grep -q '(RPATH)' || die "rpath 设置失败"

# 校验所有 DT_NEEDED 均可在包内 lib/ 解析。
while IFS= read -r soname; do
  [ -n "$soname" ] || continue
  [ "$soname" = "linux-vdso.so.1" ] && continue
  [ -e "$STAGE/lib/$soname" ] || die "缺少运行依赖: $soname"
done < <(readelf -d "$STAGE/hiwara.bin" | grep NEEDED | sed 's/.*\[\(.*\)\]/\1/')

# 安全入口：统一走包内动态加载器（参考 portable-launch.sh）。
cat > "$STAGE/portable-launch.sh" <<'SH'
#!/usr/bin/env bash
# Hiwara Linux 便携版公共启动逻辑（参考 bilibili-download）。
portable_init() {
  local caller="$1" cand
  ROOT="$(cd "$(dirname "$caller")" && pwd -P)"
  cd "$ROOT"

  export GST_PLUGIN_PATH="$ROOT/lib/gstreamer-1.0${GST_PLUGIN_PATH:+:$GST_PLUGIN_PATH}"
  export GSETTINGS_SCHEMA_DIR="$ROOT/share/glib-2.0/schemas"
  : "${XDG_DATA_DIRS:=/usr/local/share:/usr/share}"
  export XDG_DATA_DIRS="$ROOT/share:$XDG_DATA_DIRS"
  export SSL_CERT_FILE="$ROOT/etc/ssl/certs/ca-certificates.crt"

  CACHE_HOME="${HOME:-$ROOT/.cache-home}"
  export GST_REGISTRY="$CACHE_HOME/.cache/hiwara/gstreamer-registry"
  mkdir -p "$(dirname "$GST_REGISTRY")"

  LOADER=""
  for cand in "$ROOT"/lib/ld-linux* "$ROOT"/lib/ld.so; do
    [ -x "$cand" ] || continue
    LOADER="$cand"
    break
  done
  portable_wrap_helpers
}

# WebKit helper 由系统加载器 exec 会加载包内较新的 libc，老系统（glibc<2.34）
# 会崩；换成走包内加载器的包装脚本，幂等。
portable_wrap_helpers() {
  local name f
  for name in WebKitNetworkProcess WebKitWebProcess WebKitGPUProcess; do
    f="$ROOT/webkit/$name"
    if [ -f "$f" ] && [ ! -e "$f.bin" ]; then
      head -c 4 "$f" 2>/dev/null | grep -q 'ELF' || continue
      mv -f "$f" "$f.bin"
      cat > "$f" <<WRAP
#!/bin/sh
HERE=\$(cd "\$(dirname "\$0")" && pwd -P)
LOADER=\$(ls "\$HERE/../lib"/ld-linux* 2>/dev/null | head -1)
exec "\$LOADER" --library-path "\$HERE/../lib" "\$HERE/$name.bin" "\$@"
WRAP
      chmod 755 "$f"
    fi
  done
}

portable_exec() {
  local target="$1"
  shift
  if [ -n "$LOADER" ]; then
    exec "$LOADER" --library-path "$ROOT/lib" "$target" "$@"
  fi
  exec "$target" "$@"
}
SH
cat > "$STAGE/hiwara" <<'SH'
#!/usr/bin/env bash
# 银河麒麟等老 glibc 系统的 GUI 安全入口。
set -euo pipefail
. "$(dirname "$0")/portable-launch.sh"
portable_init "$0"
portable_exec "$ROOT/hiwara.bin" "$@"
SH
chmod 755 "$STAGE/portable-launch.sh" "$STAGE/hiwara"

# 桌面入口与字体资源
cp -f "$ROOT/src-tauri/icons/32x32.png" "$STAGE/hiwara.png"
mkdir -p "$STAGE/fonts"
cp -f "$ROOT/public/fonts/"*.ttf "$STAGE/fonts/"
cat > "$STAGE/Hiwara.desktop" <<'DESKTOP'
[Desktop Entry]
Name=Hiwara
Exec=hiwara
Icon=hiwara
Type=Application
Categories=Network;
DESKTOP

# 打包：外层目录名 hiwara_<version>_linux_x64_kylin_portable
PKG="hiwara_${VERSION}_linux_x64_kylin_portable"
mkdir -p "$(dirname "$OUT")"
tar -czf "$OUT" -C "$(dirname "$STAGE")" --transform "s|^$(basename "$STAGE")|$PKG|" "$(basename "$STAGE")"
log "产物：$OUT ($(du -h "$OUT" | cut -f1))"
log "运行：tar -xzf <包> && cd $PKG && ./hiwara"
