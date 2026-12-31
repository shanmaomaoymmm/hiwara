#!/usr/bin/env bash
# 华为海思 / 麒麟 Kirin（arm64）依赖环境便携包组装脚本。
#
# 以 arm64 的 linux-full 自包含包为基底，在 hiwara-builder-arm64 容器内
# 注入 Debian Mesa 25 库闭包、DRI 驱动与 libmesa17.so 兼容 shim，并给
# 便携入口加上 LD_PRELOAD 与软件渲染环境变量。
#
# 输出: release/hiwara_<version>_linux_arm64_portable-hw.tar.gz
#
# 用法: bash scripts/package-linux-hw.sh [--src <arm64-linux-full.tar.gz>] [--out <file>]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$ROOT/src-tauri/tauri.conf.json" | head -1)"
SRC="$ROOT/release/hiwara_${VERSION}_linux_arm64_portable-full.tar.gz"
# 兼容旧命名：package_app_linux_appimage_targz.sh 原样输出 hiwara_<ver>_linux-full_arm64.tar.gz，
# 统一入口在全部步骤结束后才归一化文件名，因此本脚本需同时接受旧名底包。
LEGACY_SRC="$ROOT/release/hiwara_${VERSION}_linux-full_arm64.tar.gz"
SRC_FROM_ARG=0
OUT="$ROOT/release/hiwara_${VERSION}_linux_arm64_portable-hw.tar.gz"
IMAGE="hiwara-builder-arm64:latest"

while [ $# -gt 0 ]; do
  case "$1" in
    --src) SRC="$(realpath "$2")"; SRC_FROM_ARG=1; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "未知参数: $1" >&2; exit 1 ;;
  esac
done

log() { printf '[hiwara-hw] %s\n' "$*"; }
die() { printf '[hiwara-hw] 错误: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "缺少命令: $1"; }
need tar; need docker

if [ "$SRC_FROM_ARG" = 0 ] && [ ! -f "$SRC" ] && [ -f "$LEGACY_SRC" ]; then
  SRC="$LEGACY_SRC"
  log "使用旧命名底包: $LEGACY_SRC"
fi
[ -f "$SRC" ] || die "缺少 arm64 自包含底包: $SRC（请先构建 linux-full arm64）"
docker image inspect "$IMAGE" >/dev/null 2>&1 || die "缺少 Docker 镜像: $IMAGE"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
log "解压底包: $SRC"
tar -xzf "$SRC" -C "$STAGE"
TOP="$(ls -1 "$STAGE" | head -1)"
[ -d "$STAGE/$TOP/usr/lib" ] || die "底包结构异常: 缺少 $TOP/usr/lib"
[ -f "$STAGE/$TOP/hiwara" ] || die "底包结构异常: 缺少 $TOP/hiwara"

log "在 $IMAGE 内收集 Mesa 25 + 麒麟兼容 shim"
docker run --rm \
  --user "$(id -u):$(id -g)" \
  -e MESA_LIBDIR="/stage/$TOP/usr/lib" \
  -v "$STAGE:/stage" \
  -v "$ROOT/scripts:/work/scripts:ro" \
  "$IMAGE" bash /work/scripts/container/linux/collect-kylin-mesa.sh "/stage/$TOP"

ENTRY="$STAGE/$TOP/hiwara"
grep -q 'libmesa17.so' "$ENTRY" || python3 - "$ENTRY" <<'PY'
import sys
p = sys.argv[1]
s = open(p, encoding='utf-8').read()
inject = '''# 华为海思 / 麒麟 Kirin Mesa 兼容（libmesa17.so + Mesa 25 软件渲染）
if [ -f "$HERE/usr/lib/libmesa17.so" ]; then
    export LD_PRELOAD="$HERE/usr/lib/libmesa17.so${LD_PRELOAD:+:$LD_PRELOAD}"
    . "$HERE/kylin-mesa.env"
fi
'''
marker = 'exec "$HERE/usr/bin/hiwara" "$@"'
assert marker in s, '入口脚本缺少 exec 行'
s = s.replace(marker, inject + marker, 1)
open(p, 'w', encoding='utf-8', newline='\n').write(s)
PY
chmod 0755 "$ENTRY"

NEWTOP="hiwara_${VERSION}_linux_arm64_portable-hw"
mv "$STAGE/$TOP" "$STAGE/$NEWTOP"
mkdir -p "$(dirname "$OUT")"
tar -czf "$OUT" -C "$STAGE" "$NEWTOP"
log "产物: $OUT ($(du -h "$OUT" | cut -f1))"
