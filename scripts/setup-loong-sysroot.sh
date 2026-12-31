#!/usr/bin/env bash
# 构建 loongarch64 交叉编译 sysroot（供 tauri/cargo 交叉编译 bili-desktop）。
#
# Debian trixie 的 amd64 源没有 loong64 的 Packages 索引，但 sid 源有
# （dists/sid/main/binary-loong64/Packages）。本脚本：
#   1) 用 sid loong64 源解析 webkit2gtk 的整棵依赖树；
#   2) 从 Packages 索引取 Filename/Size/SHA256，多线程并发下载 .deb（含缓存复用）；
#   3) 全部 dpkg-deb -x 解压到独立 sysroot（不污染宿主 multiarch）；
#   4) 补 flite（webkit 的 TTS 依赖，apt 依赖树未列出）与 ALSA（flite 依赖）；
#   5) 修复 flite 的 SONAME 链接（Debian 包实体为 .so.2.2，webkit 引用 .so.1）
#      以及 libc.so 链接脚本为相对路径。
#
# 下载优化：
#   - 并发数由 HIWARA_DOWNLOAD_JOBS 控制（默认 8）。
#   - 缓存目录 $HOME/loong-debs-sid 内已存在、且 Size/SHA256 与索引一致的 .deb
#     直接跳过；不会重复下载。索引解析失败时回退到原 apt-get download 串行路径。
#
# 全程不安装任何 loong64 包到宿主 dpkg 数据库，规避 multiarch 的 Breaks 冲突。
# 用法：在镜像构建阶段（有网络）执行  bash /opt/setup-loong-sysroot.sh
set -uo pipefail

SYSROOT="$HOME/loong64-sysroot"
CACHE="$HOME/loong-debs-sid"
D="$SYSROOT/usr/lib/loongarch64-linux-gnu"
JOBS="${HIWARA_DOWNLOAD_JOBS:-8}"

# 镜像候选：HIWARA_APT_MIRROR 优先，后面是备用源（USTC 风控后置末位兜底）。
# USTC 曾对整机 IP 返回 403，且高频请求时部分 pool 目录也会 403；
# 这里按“索引可用”选源，下载 worker 再按同一列表逐个回退。
MIRRORS=()
add_mirror() {
  local m="${1%/}" x
  [ -n "$m" ] || return 0
  for x in "${MIRRORS[@]}"; do [ "$x" = "$m" ] && return 0; done
  MIRRORS+=("$m")
}
add_mirror "${HIWARA_APT_MIRROR:-https://mirrors.tuna.tsinghua.edu.cn/debian}"
add_mirror "https://mirrors.tuna.tsinghua.edu.cn/debian"
add_mirror "https://mirrors.aliyun.com/debian"
add_mirror "https://mirrors.bfsu.edu.cn/debian"
add_mirror "https://mirrors.huaweicloud.com/debian"
add_mirror "https://mirrors.ustc.edu.cn/debian"
printf '%s\n' "${MIRRORS[@]}" > /tmp/bili-mirrors.txt

mirror_ok() {
  local m="$1"
  curl -fsSL --max-time 12 -o /dev/null "$m/dists/sid/InRelease" 2>/dev/null || return 1
  curl -fsSL --max-time 12 -r 0-0 -o /dev/null "$m/dists/sid/main/binary-loong64/Packages.xz" 2>/dev/null && return 0
  curl -fsSL --max-time 12 -r 0-0 -o /dev/null "$m/dists/sid/main/binary-loong64/Packages.gz" 2>/dev/null && return 0
  curl -fsSL --max-time 12 -r 0-0 -o /dev/null "$m/dists/sid/main/binary-loong64/Packages" 2>/dev/null
}

pick_mirror() {
  local m
  for m in "${MIRRORS[@]}"; do
    if mirror_ok "$m"; then
      echo "$m"
      return 0
    fi
    echo "镜像不可用（sid/loong64 索引）: $m" >&2
  done
  return 1
}

# base 镜像里写死了主源；换成实际可用源，否则 apt-get update 会整体失败。
set_apt_mirror() {
  local selected="$1" src f
  for f in /etc/apt/sources.list /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; do
    [ -f "$f" ] || continue
    # base 镜像可能仍写死默认 USTC 源，而它不在候选表里，必须单独替换。
    sed -i "s#https://mirrors.ustc.edu.cn/debian#$selected#g" "$f"
    for src in "${MIRRORS[@]}"; do
      sed -i "s#$src#$selected#g" "$f"
    done
  done
}

SID="$(pick_mirror)" || {
  echo "错误：所有 Debian 镜像都不可用，无法构建 loong64 sysroot" >&2
  exit 1
}
POOL="$SID/pool/main"
echo "镜像候选: ${MIRRORS[*]}"
echo "选用镜像: $SID"
set_apt_mirror "$SID"

mkdir -p "$SYSROOT" "$CACHE"

echo "=== 1. 配置 sid loong64 源 ==="
echo "deb [arch=loong64] $SID sid main" > /etc/apt/sources.list.d/loong64-sid.list
dpkg --add-architecture loong64
apt-get update -o Acquire::Retries=5
# 绿色版需要编译 .gschema.xml；镜像里默认没有 glib-compile-schemas。
apt-get install -y --no-install-recommends libglib2.0-bin >/dev/null

echo "=== 2. 解析 webkit2gtk 依赖闭包 ==="
apt-cache depends --recurse --no-recommends --no-suggests --no-conflicts \
  --no-breaks --no-replaces --no-enhances \
  libwebkit2gtk-4.1-0:loong64 libjavascriptcoregtk-4.1-0:loong64 \
  libwebkit2gtk-4.1-dev:loong64 libjavascriptcoregtk-4.1-dev:loong64 \
  2>/dev/null | grep -E '^\w' | sed 's/:loong64//' > /tmp/loong-pkglist.raw
# apt-cache depends 会把 libssl/libgnutls 之类的虚拟名解析掉，但 WebKit/GStreamer
# 的 DT_NEEDED 实际需要这两个 t64 实体包；显式补齐，否则绿色版缺 libssl.so.3。
printf '%s\n' libssl3t64 libgnutls30t64 libgles2 libgbm1 >> /tmp/loong-pkglist.raw
sort -u /tmp/loong-pkglist.raw > /tmp/loong-pkglist.txt
echo "候选包数: $(wc -l < /tmp/loong-pkglist.txt)"

echo "=== 3. 并发下载 loong64 .deb（缓存复用 + $JOBS 线程）==="
cd "$CACHE"

# 从 apt 索引生成下载清单：outfile<TAB>url<TAB>size<TAB>sha256。
build_fetch_list() {
  python3 - "$SID" /tmp/loong-pkglist.txt "$CACHE" <<'PY'
import gzip, lzma, os, posixpath, sys

mirror, want_file, cache_dir = sys.argv[1], sys.argv[2], sys.argv[3]
skip_exact = {'libc6', 'libc6-dev', 'libgcc-s1', 'libstdc++6', 'libatomic1'}
skip_prefix = ('libssl3', 'libgnutls')

wanted = set()
with open(want_file, encoding='utf-8') as f:
    for line in f:
        name = line.strip()
        if name and name not in skip_exact and not name.startswith(skip_prefix):
            wanted.add(name)

index = None
for suffix in ('', '.xz', '.gz'):
    names = sorted(
        name for name in os.listdir('/var/lib/apt/lists')
        if 'binary-loong64_Packages' in name and name.endswith(suffix)
    )
    if names:
        index = os.path.join('/var/lib/apt/lists', names[0])
        break
if not index:
    sys.exit(2)

opener = open
if index.endswith('.xz'):
    opener = lzma.open
elif index.endswith('.gz'):
    opener = gzip.open

meta = {}
pkg = filename = size = sha = None
def flush():
    global pkg, filename, size, sha
    if pkg and filename and pkg not in meta:
        meta[pkg] = (filename, size, sha)
    pkg = filename = size = sha = None

with opener(index, 'rt', encoding='utf-8', errors='replace') as f:
    for line in f:
        line = line.rstrip('\r\n')
        if not line:
            flush()
        elif line.startswith('Package: '):
            pkg = line[9:].strip()
        elif line.startswith('Filename: '):
            filename = line[10:].strip()
        elif line.startswith('Size: '):
            size = line[6:].strip()
        elif line.startswith('SHA256: '):
            sha = line[8:].strip()
flush()

rows = []
for name in sorted(wanted):
    if name not in meta:
        continue
    filename, size, sha = meta[name]
    out = posixpath.join(cache_dir, posixpath.basename(filename))
    url = mirror.rstrip('/') + '/' + filename.lstrip('/')
    rows.append(f'{out}\t{url}\t{size or "-"}\t{sha or "-"}')
if not rows:
    sys.exit(3)
sys.stdout.write('\n'.join(rows) + '\n')
PY
}

# 单包 worker：先校验缓存，命中就跳过；否则下载到临时文件、校验后原子替换。
cat > /tmp/bili-dl-one.sh <<'EOS'
#!/usr/bin/env bash
out="$1"; url="$2"; size="$3"; sha="$4"

valid() {
  local f="$1" s
  [ -s "$f" ] || return 1
  if [ "$size" != '-' ]; then
    s="$(stat -c%s "$f" 2>/dev/null || echo 0)"
    [ "$s" = "$size" ] || return 1
  fi
  if [ "$sha" != '-' ] && command -v sha256sum >/dev/null 2>&1; then
    s="$(sha256sum "$f" | awk '{print $1}')"
    [ "$s" = "$sha" ] || return 1
  fi
  return 0
}

if valid "$out"; then
  echo CACHED
  exit 0
fi

tmp="${out}.part.$$"
# 主源失败或校验不过时，按镜像候选列表逐个换主机重试。
MIRROR_LIST=()
if [ -f /tmp/bili-mirrors.txt ]; then
  mapfile -t MIRROR_LIST < /tmp/bili-mirrors.txt
fi
# URL 形如 <镜像根>/debian/pool/main/...；rel_path 去掉主机和 debian 前缀，
# 才能与各候选的“镜像根”拼回正确地址。
rel_path="$(printf '%s' "$url" | sed -E 's#^https?://[^/]+/[^/]+/##')"
try_download() {
  curl -fsSL --retry 1 --retry-delay 1 --max-time 180 -o "$tmp" "$1" && valid "$tmp"
}
ok=0
if try_download "$url"; then
  ok=1
else
  for base in "${MIRROR_LIST[@]}"; do
    candidate="$base/$rel_path"
    [ "$candidate" = "$url" ] && continue
    if try_download "$candidate"; then
      ok=1
      break
    fi
  done
fi
if [ "$ok" -eq 1 ]; then
  mv -f "$tmp" "$out"
  echo OK
  exit 0
fi
rm -f "$tmp"
echo "下载失败(含备用源): $url" >&2
echo FAIL
exit 1
EOS
chmod +x /tmp/bili-dl-one.sh

downloaded=0
if command -v python3 >/dev/null 2>&1 && build_fetch_list > /tmp/loong-fetch.tsv; then
  total="$(wc -l < /tmp/loong-fetch.tsv)"
  echo "清单包数: $total，并发线程: $JOBS"
  result="$(xargs -P "$JOBS" -n 4 /tmp/bili-dl-one.sh < /tmp/loong-fetch.tsv 2>/dev/null || true)"
  cached="$(printf '%s\n' "$result" | grep -c '^CACHED$' || true)"
  echo "首轮完成，命中缓存: $cached"

  # 镜像站对高并发会限流（单 URL 单独 curl 正常，但并发时部分连接被丢弃）。
  # 用低并发再跑 2 轮：worker 对已存在且校验通过的文件直接返回 CACHED，
  # 只对缺失/损坏的包重新下载，通常一轮即可补齐。
  for round in 1 2; do
    : > /tmp/loong-retry.tsv
    while IFS=$'\t' read -r out url size sha; do
      [ -s "$out" ] || printf '%s\t%s\t%s\t%s\n' "$out" "$url" "$size" "$sha" >> /tmp/loong-retry.tsv
    done < /tmp/loong-fetch.tsv
    missing="$(wc -l < /tmp/loong-retry.tsv)"
    [ "$missing" -eq 0 ] && break
    echo "补漏第 $round 轮：缺失 $missing 个，低并发重试"
    xargs -P 4 -n 4 /tmp/bili-dl-one.sh < /tmp/loong-retry.tsv >/dev/null 2>&1 || true
  done

  downloaded=0
  while IFS=$'\t' read -r out url size sha; do
    [ -s "$out" ] && downloaded=$((downloaded + 1))
  done < /tmp/loong-fetch.tsv
  echo "缓存命中 $cached 个，最终可用 $downloaded / $total 个"
  if [ "$downloaded" -lt "$total" ]; then
    echo "警告: 仍有 $((total - downloaded)) 个依赖包未取到，sysroot 可能不完整" >&2
  fi
else
  echo "索引解析不可用，回退到 apt-get download（串行）"
  n=0
  while read -r pkg; do
    [ -z "$pkg" ] && continue
    # 这些由交叉工具链 sysroot 提供；从 Debian 下载会与宿主 multiarch 冲突或无用。
    case "$pkg" in
      libc6|libc6-dev|libgcc-s1|libstdc++6|libatomic1) continue ;;
    esac
    apt-get download "${pkg}:loong64" >/dev/null 2>&1 && n=$((n + 1))
  done < /tmp/loong-pkglist.txt
  downloaded="$n"
fi
echo "可用包: $downloaded 个"

# libssl/libgnutls 是 WebKit/GStreamer 插件的 DT_NEEDED，但不会出现在 apt 依赖树里。
# 索引解析路径可能漏掉它们，这里直接从 sid loong64 源补下实体包。
(cd "$CACHE" && apt-get download libssl3t64:loong64 libgnutls30t64:loong64 >/dev/null 2>&1) || true

echo "=== 4. 补 flite 与 ALSA（webkit DT_NEEDED 需要，但不在 apt 依赖树中）==="
# flite：webkit 的语音合成后端；ALSA：flite.so 依赖 libasound.so.2。
# 原先靠解析 pool 的 HTML 目录列表，但 USTC 已不返回该列表（空/404），
# 导致 flite 从未下到、链接时报 cannot find -lflite。改为从本地 Packages
# 索引按包名取 Filename，走同一个带校验/补漏的 worker。
: > /tmp/loong-extra.tsv
python3 - "$SID" "$CACHE" <<'PY'
import lzma, gzip, os, posixpath, sys
mirror, cache_dir = sys.argv[1], sys.argv[2]
extra = ['libflite1', 'flite1-dev', 'libasound2t64', 'libasound2-dev',
         'libatopology2t64', 'libatopology-dev', 'libasound2-data']
index = None
for name in sorted(os.listdir('/var/lib/apt/lists')):
    if 'binary-loong64_Packages' in name:
        index = os.path.join('/var/lib/apt/lists', name)
        break
if not index:
    sys.exit(0)
opener = lzma.open if index.endswith('.xz') else (gzip.open if index.endswith('.gz') else open)
meta = {}; pkg = fn = sz = sha = None
def flush():
    global pkg, fn, sz, sha
    if pkg and fn and pkg not in meta: meta[pkg] = (fn, sz, sha)
    pkg = fn = sz = sha = None
with opener(index, 'rt', encoding='utf-8', errors='replace') as f:
    for line in f:
        line = line.rstrip('\r\n')
        if not line: flush()
        elif line.startswith('Package: '): pkg = line[9:].strip()
        elif line.startswith('Filename: '): fn = line[10:].strip()
        elif line.startswith('Size: '): sz = line[6:].strip()
        elif line.startswith('SHA256: '): sha = line[8:].strip()
flush()
rows = []
for name in extra:
    if name not in meta: continue
    fn, sz, sha = meta[name]
    out = posixpath.join(cache_dir, posixpath.basename(fn))
    url = mirror.rstrip('/') + '/' + fn.lstrip('/')
    rows.append(f'{out}\t{url}\t{sz or "-"}\t{sha or "-"}')
if rows:
    with open('/tmp/loong-extra.tsv', 'w', encoding='utf-8') as f:
        f.write('\n'.join(rows) + '\n')
    print(f'补包清单: {len(rows)} 个')
PY
if [ -s /tmp/loong-extra.tsv ]; then
  xargs -P 4 -n 4 /tmp/bili-dl-one.sh < /tmp/loong-extra.tsv >/dev/null 2>&1 || true
fi

echo "=== 5. 全部解压到 sysroot ==="
u=0
for deb in "$CACHE"/*.deb; do
  [ -f "$deb" ] || continue
  dpkg-deb -x "$deb" "$SYSROOT" 2>/dev/null && u=$((u + 1))
done
echo "解压: $u 个"

echo "=== 6. 修复 SONAME 链接与 libc.so ==="
(cd "$D"
# flite 实体为 libflite*.so.2.2，webkit 引用 .so.1，链接器 -l 需要 .so。
for f in libflite*.so.2.2; do
  [ -f "$f" ] || continue
  ln -sfn "$f" "${f%.2.2}.1"
  ln -sfn "$f" "${f%.so.2.2}.so"
done)
cat > "$D/libc.so" <<'EOF'
/* GNU ld script */
OUTPUT_FORMAT(elf64-loongarch)
GROUP ( libc.so.6 libc_nonshared.a AS_NEEDED ( ld-linux-loongarch-lp64d.so.1 ) )
EOF

echo "=== 7. 校验 ==="
export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_PATH="$D/pkgconfig:$SYSROOT/usr/share/pkgconfig"
export PKG_CONFIG_SYSROOT_DIR="$SYSROOT"
pkg-config --modversion webkit2gtk-4.1 2>&1 || echo "pkg-config FAILED"
miss=0
for lib in $(loongarch64-linux-gnu-readelf -d "$D/libwebkit2gtk-4.1.so.0" 2>/dev/null \
    | grep NEEDED | sed 's/.*\[\(.*\)\]/\1/'); do
  found=0
  for dd in "$D" /usr/lib/loongarch64-linux-gnu /usr/loongarch64-linux-gnu/lib; do
    for f in "$dd/$lib" "$dd/$lib."*; do [ -e "$f" ] && found=1 && break 2; done
  done
  [ "$found" -eq 0 ] && { echo "MISSING: $lib"; miss=$((miss + 1)); }
done
echo "DT_NEEDED 缺失数: $miss（libstdc++/libgcc_s 由工具链提供，可忽略）"

echo "=== 8. 保留绿色版运行时包（必须在清理 $CACHE 之前）==="
# tar.gz 自包含依赖需要从 loong64 运行时 .deb 解包（不能读宿主 /usr/lib）。
# 这里在同一层把 .deb 与包列表留到 /opt，供 collect-runtime-deps.sh 使用。
mkdir -p /opt/loong64-runtime-debs
cp -f "$CACHE"/*.deb /opt/loong64-runtime-debs/ 2>/dev/null || true
cp -f /tmp/loong-pkglist.txt /opt/loong64-runtime-pkgs.txt
echo "保留运行时 .deb: $(find /opt/loong64-runtime-debs -maxdepth 1 -name '*.deb' | wc -l) 个"

echo "=== 9. 精简镜像体积（必须在本层完成，才能回收下层空间）==="
# sysroot 只被 pkg-config（-sysroot-dir）与链接器 -L / -rpath-link 引用：
# 交叉架构的可执行文件、文档、locale、ispell 等不参与链接，删除不影响打包。
find "$SYSROOT/usr/lib" -mindepth 1 -maxdepth 1 \
  ! -name loongarch64-linux-gnu ! -name pkgconfig -exec rm -rf {} + 2>/dev/null || true
find "$SYSROOT/usr/share" -mindepth 1 -maxdepth 1 \
  ! -name pkgconfig -exec rm -rf {} + 2>/dev/null || true
rm -rf "$SYSROOT/usr/bin" "$SYSROOT/usr/sbin" "$SYSROOT/usr/libexec" "$SYSROOT/var"

# $CACHE 仅用于本次解压/校验；运行时 .deb 已另存到 /opt/loong64-runtime-debs。
rm -rf "$CACHE"
# apt 索引与缓存同样不参与离线打包；与解压同层删除才能真正缩小镜像。
apt-get clean
rm -rf /var/lib/apt/lists/*
rm -f /tmp/bili-dl-one.sh /tmp/bili-mirrors.txt /tmp/loong-fetch.tsv \
      /tmp/loong-retry.tsv /tmp/loong-extra.tsv /tmp/loong-pkglist.txt
echo "=== sysroot 就绪：$SYSROOT（已精简）==="
