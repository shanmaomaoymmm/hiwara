# hiwara macOS 交叉打包镜像（仅本机使用，不分发）
# 基于现有 WSL 中用 debootstrap 生成的 bili-dl-rootfs:local，不新建 WSL、不拉 Docker Hub。
FROM bili-dl-rootfs:local

ENV DEBIAN_FRONTEND=noninteractive \
    PATH="/root/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
    CARGO_HOME=/root/.cargo \
    RUSTUP_HOME=/root/.rustup \
    MACOSX_DEPLOYMENT_TARGET=11.0 \
    SDKROOT=/opt/MacOSX11.3.sdk \
    RUSTUP_DIST_SERVER=https://rsproxy.cn \
    RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup

SHELL ["/bin/bash", "-c"]

RUN apt-get update && apt-get install -y --no-install-recommends \
      python3 file zip curl xz-utils ca-certificates genisoimage libclang1-19 \
      build-essential pkg-config \
    && apt-get clean && rm -rf /var/lib/apt/lists/*

ARG NODE_VERSION=22.22.2
RUN set -eu; \
    curl -fsSL --max-time 300 \
      "https://registry.npmmirror.com/-/binary/node/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-x64.tar.xz" \
      -o /tmp/node.tar.xz; \
    mkdir -p /opt/node22; \
    tar -xJf /tmp/node.tar.xz -C /opt/node22 --strip-components=1; \
    rm -f /tmp/node.tar.xz; \
    ln -sf /opt/node22/bin/node /usr/local/bin/node; \
    ln -sf /opt/node22/bin/npm /usr/local/bin/npm; \
    ln -sf /opt/node22/bin/npx /usr/local/bin/npx; \
    node -v

ARG ZIG_VERSION=0.15.2
COPY .workbuddy/macos-deps/zig-x86_64-linux-${ZIG_VERSION}.tar.xz /tmp/zig.tar.xz
RUN set -eu; \
    mkdir -p /opt; \
    tar -xJf /tmp/zig.tar.xz -C /opt; \
    ZIG_DIR="$(find /opt -maxdepth 1 -type d -name 'zig-*' | head -1)"; \
    [ -n "$ZIG_DIR" ] && [ -x "$ZIG_DIR/zig" ] || { echo "[docker] zig 解压异常" >&2; exit 1; }; \
    rm -rf /opt/zig; \
    mv "$ZIG_DIR" /opt/zig; \
    ln -sf /opt/zig/zig /usr/local/bin/zig; \
    rm -f /tmp/zig.tar.xz; \
    zig version

COPY .workbuddy/macos-deps/MacOSX11.3.sdk.tar.xz /tmp/sdk.tar.xz
RUN set -eu; \
    mkdir -p /opt; \
    tar -xJf /tmp/sdk.tar.xz -C /opt; \
    [ -d /opt/MacOSX11.3.sdk ] || { echo "[docker] SDK 解压异常" >&2; exit 1; }; \
    rm -f /tmp/sdk.tar.xz; \
    echo "[docker] SDK 就绪: /opt/MacOSX11.3.sdk"

COPY .workbuddy/macos-deps/zapp_Linux_x86_64.tar.gz /tmp/zapp.tar.gz
RUN set -eu; \
    tar -xzf /tmp/zapp.tar.gz -C /usr/local/bin zapp; \
    chmod 755 /usr/local/bin/zapp; \
    rm -f /tmp/zapp.tar.gz; \
    zapp --version 2>&1 | head -1 || true

RUN set -eu; \
    curl -fsSL https://rsproxy.cn/rustup-init.sh -o /tmp/rustup-init.sh; \
    sh /tmp/rustup-init.sh -y --profile minimal --default-toolchain stable; \
    rm -f /tmp/rustup-init.sh; \
    mkdir -p "$CARGO_HOME"; \
    printf '[source.crates-io]\nreplace-with = "rsproxy"\n[source.rsproxy]\nregistry = "sparse+https://rsproxy.cn/index/"\n' > "$CARGO_HOME/config.toml"; \
    rustup target add x86_64-apple-darwin aarch64-apple-darwin; \
    cargo install --locked cargo-zigbuild apple-codesign; \
    rustc -V; cargo zigbuild --help >/dev/null; rcodesign --version

WORKDIR /workspace
CMD ["bash", "scripts/macos/build.sh", "--help"]
