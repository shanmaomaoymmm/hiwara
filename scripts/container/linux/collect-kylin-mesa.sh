#!/usr/bin/env bash
# arm64-hw 麒麟专用包：内置 Debian 13 Mesa 25 全套 + mesa 兼容 shim（参考 bilibili-download）。
# 在 arm64 构建容器内运行：
#   MESA_LIBDIR=<portable>/usr/lib bash scripts/container/linux/collect-kylin-mesa.sh <portable-dir>
#
# 背景：银河麒麟 Kirin 9006C 笔记本用包内 Debian glibc 启动 WebKit 后，
# 系统 Mesa 依赖麒麟私有符号 mesa_memcpy@GLIBC_2.17 而崩溃。这里：
#   1. 编译 8.5KB shim 导出这三个符号（LD_PRELOAD 兜住系统 Mesa / Vulkan ICD）；
#   2. 内置 Debian Mesa 25 库闭包与 DRI 驱动，避免依赖宿主 Mesa 版本；
#   3. 写出 kylin-mesa.env 供入口脚本设置 LIBGL_ALWAYS_SOFTWARE 等变量。
set -euo pipefail

PORTABLE="${1:-}"
log() { printf '[kylin-mesa] %s\n' "$*"; }
die() { printf '[kylin-mesa] 错误: %s\n' "$*" >&2; exit 1; }

[ -n "$PORTABLE" ] && [ -d "$PORTABLE" ] || die "用法: bash $0 <portable-dir>（目录须存在）"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
LIB_OUT="${MESA_LIBDIR:-$PORTABLE/lib}"
DRI_OUT="$LIB_OUT/dri"
SYS_LIB=/usr/lib/aarch64-linux-gnu
mkdir -p "$LIB_OUT" "$DRI_OUT"

# ---- 1. 编译兼容 shim ----
CC="${CC:-aarch64-linux-gnu-gcc}"
command -v "$CC" >/dev/null 2>&1 || CC=gcc
command -v "$CC" >/dev/null 2>&1 || die "缺少交叉编译器 $CC"
"$CC" -shared -fPIC -O2 -s -o "$LIB_OUT/libmesa17.so" \
  "$SCRIPT_DIR/kylin-mesa/mesa-compat.c" \
  -Wl,--version-script="$SCRIPT_DIR/kylin-mesa/mesa-compat.map" \
  -Wl,-soname,libmesa17.so
chmod 755 "$LIB_OUT/libmesa17.so"
log "编译 mesa 兼容 shim: $LIB_OUT/libmesa17.so ($(stat -c%s "$LIB_OUT/libmesa17.so") 字节)"

# ---- 2. 收集 Mesa 25 库闭包 ----
MESA_PKGS=(
  libegl-mesa0 libglx-mesa0 libgbm1 libgl1-mesa-dri mesa-libgallium
  libgl1 libegl1 libgles2 libglx0 libgbm1 libllvm19 libz3-4 libglvnd0
)
QUEUE=()
declare -A SEEN=()
enqueue_real() {
  local src="$1" real name soname
  real="$(readlink -f "$src" 2>/dev/null || true)"
  [ -f "$real" ] || return 1
  name="$(basename "$real")"
  soname="$(basename "$src")"
  if [ -n "${SEEN[$name]:-}" ]; then
    [ "$soname" != "$name" ] && [ ! -e "$LIB_OUT/$soname" ] && ln -sfn "$name" "$LIB_OUT/$soname"
    return 0
  fi
  SEEN["$name"]=1
  if [ ! -e "$LIB_OUT/$name" ]; then
    cp -fL "$real" "$LIB_OUT/$name"
    chmod 755 "$LIB_OUT/$name"
  fi
  if [ "$soname" != "$name" ] && [ ! -e "$LIB_OUT/$soname" ]; then
    ln -sfn "$name" "$LIB_OUT/$soname"
  fi
  QUEUE+=("$LIB_OUT/$name")
  return 0
}

for pkg in "${MESA_PKGS[@]}"; do
  # 构建镜像为 amd64 宿主 + arm64 foreign multiarch，需显式查 :arm64 包；
  # 若镜像本身是 aarch64 原生环境则回退到无后缀包名。
  pkg_query="$pkg:arm64"
  dpkg-query -W -f='${Status}' "$pkg_query" 2>/dev/null | grep -q 'install ok installed' || pkg_query="$pkg"
  while IFS= read -r f; do
    [ -f "$f" ] || continue
    case "$f" in
      *.so|*.so.*) enqueue_real "$f" || true ;;
    esac
  done < <(dpkg -L "$pkg_query" 2>/dev/null | grep -E '\.so($|\.)' || true)
done

process_queue() {
  local f soname src real name dir
  while [ "${#QUEUE[@]}" -gt 0 ]; do
    f="${QUEUE[0]}"
    QUEUE=("${QUEUE[@]:1}")
    [ -f "$f" ] || continue
    while IFS= read -r soname; do
      [ -n "$soname" ] || continue
      case "$soname" in
        linux-vdso.so.1|ld-linux-aarch64.so.1) continue ;;
      esac
      [ -e "$LIB_OUT/$soname" ] && continue
      src=""
      for dir in "$SYS_LIB" /lib/aarch64-linux-gnu /usr/lib/aarch64-linux-gnu; do
        if [ -e "$dir/$soname" ]; then src="$dir/$soname"; break; fi
      done
      if [ -z "$src" ]; then
        src="$(find /usr/lib/aarch64-linux-gnu /lib/aarch64-linux-gnu -name "$soname" -print -quit 2>/dev/null || true)"
      fi
      [ -n "$src" ] || { log "警告: 无法解析 $soname（来自 $(basename "$f")）"; continue; }
      real="$(readlink -f "$src")"
      name="$(basename "$real")"
      if [ ! -e "$LIB_OUT/$name" ]; then
        cp -fL "$real" "$LIB_OUT/$name"
        chmod 755 "$LIB_OUT/$name"
      fi
      if [ "$name" != "$soname" ] && [ ! -e "$LIB_OUT/$soname" ]; then
        ln -sfn "$name" "$LIB_OUT/$soname"
      fi
      if [ -z "${SEEN[$name]:-}" ]; then
        SEEN["$name"]=1
        QUEUE+=("$LIB_OUT/$name")
      fi
    done < <(readelf -d "$f" 2>/dev/null | grep NEEDED | sed 's/.*\[\(.*\)\]/\1/')
  done
}
process_queue
log "Mesa 25 库闭包收集完成（$(( ${#SEEN[@]} )) 个实体）"

# ---- 3. DRI 驱动 ----
for drv in swrast_dri.so kms_swrast_dri.so kirin_dri.so panfrost_dri.so; do
  [ -f "$SYS_LIB/dri/$drv" ] || continue
  cp -fL "$SYS_LIB/dri/$drv" "$DRI_OUT/$drv"
  chmod 755 "$DRI_OUT/$drv"
  log "复制 DRI 驱动: $drv"
done

# ---- 4. 环境变量片段 ----
cat > "$PORTABLE/kylin-mesa.env" <<'EOF'
# arm64-hw 麒麟专用环境变量，由入口脚本 source。
export LIBGL_ALWAYS_SOFTWARE=1
export MESA_GL_VERSION_OVERRIDE=4.5
export GALLIUM_DRIVER=llvmpipe
EOF
chmod 644 "$PORTABLE/kylin-mesa.env"

# ---- 5. 校验 ----
for required in libmesa17.so libEGL_mesa.so.0 libGLX_mesa.so.0 dri/swrast_dri.so; do
  [ -e "$LIB_OUT/$required" ] || die "缺少关键文件: $LIB_OUT/$required"
done
compgen -G "$LIB_OUT/libgallium-*.so" >/dev/null || die "缺少关键文件: $LIB_OUT/libgallium-*.so"
log "完成: Mesa 25 + shim 已内置到 $PORTABLE"
