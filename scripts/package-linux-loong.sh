#!/usr/bin/env bash
# Linux loong64（龙芯 LoongArch64）打包脚本，在 hiwara-builder-loong64 容器内运行。
#
# tauri-bundler 不认识 loongarch64 triple，因此：
#   - 直接 cargo build --target loongarch64-unknown-linux-gnu
#   - deb 用 dpkg-deb 手工组装（Architecture: loong64）
#   - tgz-full 从 /opt/loong64-runtime-debs 解出运行时依赖闭包并组装便携目录
#
# 用法（容器内，/work 为挂载的项目根目录）：
#   bash scripts/package-linux-loong.sh [--type deb,tgz-full]
set -euo pipefail
ROOT="${HIWARA_WORKDIR:-/work}"
cd "$ROOT"
VERSION="$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' src-tauri/tauri.conf.json | head -1)"
RELEASE="$ROOT/release"
OUT_TYPES="deb,tgz-full"
RUNTIME_DEBS="${HIWARA_LOONG_DEBS:-/opt/loong64-runtime-debs}"
SYSROOT="${SYSROOT:-/root/loong64-sysroot}"
LIBDIR="$SYSROOT/usr/lib/loongarch64-linux-gnu"

while [ $# -gt 0 ]; do
  case "$1" in
    --type) OUT_TYPES="$2"; shift 2 ;;
    *) echo "未知参数: $1" >&2; exit 1 ;;
  esac
done

log() { printf '[hiwara-loong64] %s\n' "$*"; }
die() { printf '[hiwara-loong64] 错误: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "缺少命令: $1"; }
need cargo; need patchelf; need dpkg-deb; need tar

IFS=',' read -r -a TYPES <<< "$OUT_TYPES"
mkdir -p "$RELEASE"

# WebKit 依赖链需沿 DT_NEEDED 解析间接符号，并显式链接仅提供静态库的 flite 组件。
FLITE_LIBS=(flite flite_cmulex flite_usenglish flite_cmu_us_awb
  flite_cmu_us_kal flite_cmu_us_kal16 flite_cmu_us_rms flite_cmu_us_slt
  flite_cmu_time_awb flite_cmu_grapheme_lang flite_cmu_grapheme_lex
  flite_cmu_indic_lang flite_cmu_indic_lex)
RUSTFLAGS_EXTRA="-C link-arg=-Wl,-rpath-link,$LIBDIR -C link-arg=-Wl,--no-as-needed -C link-arg=-L$LIBDIR"
for n in "${FLITE_LIBS[@]}"; do
  RUSTFLAGS_EXTRA="$RUSTFLAGS_EXTRA -C link-arg=-l$n"
done
export RUSTFLAGS="${RUSTFLAGS:-} $RUSTFLAGS_EXTRA"
export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_SYSROOT_DIR="$SYSROOT"
export PKG_CONFIG_PATH="$LIBDIR/pkgconfig:$SYSROOT/usr/share/pkgconfig"
export CC_loongarch64_unknown_linux_gnu="${CC_loongarch64_unknown_linux_gnu:-loongarch64-linux-gnu-gcc}"
export CARGO_TARGET_LOONGARCH64_UNKNOWN_LINUX_GNU_LINKER="$CC_loongarch64_unknown_linux_gnu"

log "编译 loongarch64-unknown-linux-gnu ..."
. "$HOME/.cargo/env"
if [ ! -f "$CARGO_HOME/config.toml" ]; then
  cp -f "$ROOT/docker/config/cargo-config-ustc.toml" "$CARGO_HOME/config.toml"
fi
cargo build --manifest-path src-tauri/Cargo.toml --release --target loongarch64-unknown-linux-gnu --features tauri/custom-protocol
BIN="$ROOT/src-tauri/target/loongarch64-unknown-linux-gnu/release/hiwara"
[ -f "$BIN" ] || die "未找到编译产物: $BIN"
loongarch64-linux-gnu-readelf -h "$BIN" | grep -q 'LoongArch' || die "不是 LoongArch ELF: $BIN"
log "编译完成: $(stat -c%s "$BIN") 字节"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

# ---------- deb ----------
if [[ " ${TYPES[*]} " == *" deb "* ]]; then
  log "组装 loong64 deb ..."
  DEBROOT="$STAGE/deb"
  mkdir -p "$DEBROOT/DEBIAN" "$DEBROOT/usr/bin" \
           "$DEBROOT/usr/share/applications" "$DEBROOT/usr/share/icons/hicolor/256x256/apps"
  install -m755 "$BIN" "$DEBROOT/usr/bin/hiwara"
  cp -f "$ROOT/src-tauri/icons/32x32.png" "$DEBROOT/usr/share/icons/hicolor/256x256/apps/hiwara.png"
  cat > "$DEBROOT/usr/share/applications/Hiwara.desktop" <<'DESKTOP'
[Desktop Entry]
Name=Hiwara
Exec=hiwara
Icon=hiwara
Type=Application
Categories=Network;
DESKTOP
  SIZE="$(du -sk "$DEBROOT" | cut -f1)"
  cat > "$DEBROOT/DEBIAN/control" <<EOF
Package: hiwara
Version: $VERSION
Architecture: loong64
Installed-Size: $SIZE
Maintainer: Hiwara
Priority: optional
Depends: libwebkit2gtk-4.1-0, libgtk-3-0
Description: Hiwara - LoongArch64 desktop client
EOF
  (cd "$DEBROOT" && find usr -type f -exec md5sum {} \; > DEBIAN/md5sums)
  chmod 755 "$DEBROOT" "$DEBROOT/DEBIAN"
  OUT="$RELEASE/hiwara_${VERSION}_linux_loong64_setup.deb"
  rm -f "$OUT"
  dpkg-deb --root-owner-group -b "$DEBROOT" "$OUT"
  log "产物: $OUT ($(du -h "$OUT" | cut -f1))"
fi

# ---------- tgz（带依赖环境） ----------
if [[ " ${TYPES[*]} " == *" tgz-full "* ]]; then
  [ -d "$RUNTIME_DEBS" ] || die "缺少 loong64 运行时 .deb: $RUNTIME_DEBS"
  log "组装 loong64 自包含便携包 ..."
  TOP="hiwara_${VERSION}_linux_loong64_portable-full"
  PKG="$STAGE/$TOP"
  mkdir -p "$PKG/usr/bin" "$PKG/usr/share/glib-2.0/schemas"
  count=0
  for deb in "$RUNTIME_DEBS"/*.deb; do
    [ -f "$deb" ] || continue
    dpkg-deb -x "$deb" "$PKG" 2>/dev/null || true
    count=$((count + 1))
  done
  log "解包运行时依赖: $count 个 .deb"
  cp -fL "$BIN" "$PKG/usr/bin/hiwara"
  chmod 755 "$PKG/usr/bin/hiwara"
  patchelf --force-rpath --set-rpath '$ORIGIN/../lib/loongarch64-linux-gnu' "$PKG/usr/bin/hiwara"
  cp -f "$ROOT/src-tauri/icons/32x32.png" "$PKG/hiwara.png"
  cat > "$PKG/Hiwara.desktop" <<'DESKTOP'
[Desktop Entry]
Name=Hiwara
Exec=hiwara
Icon=hiwara
Type=Application
Categories=Network;
DESKTOP
  cat > "$PKG/hiwara" <<'ENTRY'
#!/bin/sh
HERE="$(cd "$(dirname "$0")" && pwd -P)"
LIB="$HERE/usr/lib/loongarch64-linux-gnu"
export LD_LIBRARY_PATH="$LIB${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export GSETTINGS_SCHEMA_DIR="$HERE/usr/share/glib-2.0/schemas"
export GST_PLUGIN_PATH="$LIB/gstreamer-1.0"
export XDG_DATA_DIRS="$HERE/usr/share:${XDG_DATA_DIRS:-/usr/share}"
export SSL_CERT_FILE="$HERE/etc/ssl/certs/ca-certificates.crt"
export WEBKIT_EXEC_PATH="$LIB/webkit2gtk-4.1"
if [ -d "$LIB/webkit2gtk-4.1" ]; then
    WK=/tmp/.hiwara-wk
    [ -d "$WK" ] || mkdir -m 700 "$WK" 2>/dev/null || true
    for f in "$LIB/webkit2gtk-4.1"/*; do
        [ -e "$f" ] && ln -sfn "$f" "$WK/${f##*/}" 2>/dev/null || true
    done
    export WEBKIT_EXEC_PATH="$WK"
fi
exec "$HERE/usr/bin/hiwara" "$@"
ENTRY
  chmod 755 "$PKG/hiwara"
  OUT="$RELEASE/hiwara_${VERSION}_linux_loong64_portable-full.tar.gz"
  rm -f "$OUT"
  tar -czf "$OUT" -C "$STAGE" "$TOP"
  log "产物: $OUT ($(du -h "$OUT" | cut -f1))"
fi
