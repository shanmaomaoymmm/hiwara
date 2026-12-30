#!/usr/bin/env bash
# 在现有 WSL Debian（不新建 WSL）中用 Docker 交叉打包 hiwara macOS 产物。
# 用法（WSL 内，root 或 docker 组用户）：
#   bash scripts/macos/package.sh [--arch all] [--type all] [--rebuild-image]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BILI_CACHE="/mnt/c/Users/Qisato/Desktop/Code/bilibili-download/.cache/macos-deps"
DEPS="$ROOT/.workbuddy/macos-deps"
IMAGE="${HIWARA_MACOS_IMAGE:-hiwara-macos-builder:local}"
BASE_IMAGE="${HIWARA_MACOS_BASE_IMAGE:-bili-dl-rootfs:local}"
ARGS=()
REBUILD=0
while [ $# -gt 0 ]; do
  case "$1" in
    --rebuild-image) REBUILD=1; shift ;;
    *) ARGS+=("$1"); shift ;;
  esac
done

log() { printf '[hiwara-package] %s\n' "$*"; }
die() { printf '[hiwara-package] 错误: %s\n' "$*" >&2; exit 1; }

command -v docker >/dev/null 2>&1 || die "当前 WSL 中未找到 docker"

# 依赖复用 bilibili-download 已校验缓存，缺失则从原源下载
mkdir -p "$DEPS"
need_dep() {
  local name="$1" url="$2"
  [ -s "$DEPS/$name" ] && return 0
  [ -s "$BILI_CACHE/$name" ] && { cp "$BILI_CACHE/$name" "$DEPS/$name"; return 0; }
  log "下载 $name ..."
  curl -fL --max-time 900 "$url" -o "$DEPS/$name"
}
need_dep "MacOSX11.3.sdk.tar.xz" \
  "https://github.com/phracker/MacOSX-SDKs/releases/download/11.3/MacOSX11.3.sdk.tar.xz"
need_dep "zig-x86_64-linux-0.15.2.tar.xz" \
  "https://zig.linus.dev/zig/0.15.2/zig-x86_64-linux-0.15.2.tar.xz"
need_dep "zapp_Linux_x86_64.tar.gz" \
  "https://github.com/ironpark/zapp/releases/download/v1.7.1/zapp_Linux_x86_64.tar.gz"

# 基础镜像来自现有 WSL 的 debootstrap，不新建 WSL、不拉取 Docker Hub
docker image inspect "$BASE_IMAGE" >/dev/null 2>&1 || die "缺少基础镜像 $BASE_IMAGE"

# 临时 .dockerignore 避免把 node_modules/target 送入构建上下文
IGNORE_STAGED=0
if [ ! -e "$ROOT/.dockerignore" ]; then
  printf 'node_modules\ntarget\nsrc-tauri/target\ndist\n.git\n.workbuddy/*\n!.workbuddy/macos-deps\nrelease\n' > "$ROOT/.dockerignore"
  IGNORE_STAGED=1
  trap 'rm -f "$ROOT/.dockerignore"' EXIT
fi

if [ "$REBUILD" -eq 1 ] || ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
  log "构建镜像 $IMAGE"
  docker build -f "$ROOT/scripts/macos/Dockerfile" -t "$IMAGE" \
    --build-arg "BASE_IMAGE=$BASE_IMAGE" "$ROOT"
fi
[ "$IGNORE_STAGED" -eq 1 ] && { rm -f "$ROOT/.dockerignore"; trap - EXIT; }

log "容器内交叉打包 macOS ..."
docker run --rm -i --network host \
  -v "$ROOT:/workspace" -w /workspace \
  -e "SDKROOT=/opt/MacOSX11.3.sdk" -e "MACOSX_DEPLOYMENT_TARGET=11.0" \
  "$IMAGE" bash scripts/macos/build.sh "${ARGS[@]}"
log "完成，产物位于 $ROOT/release"
