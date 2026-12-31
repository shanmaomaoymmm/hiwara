#!/usr/bin/env bash
# Bootstrap a Linux / WSL toolchain for building an unsigned iOS IPA without
# macOS or Xcode:
#   - Swift 5.8.1 Linux (swift.org, matches iPhoneOS16.5 SDK swiftinterface)
#   - community iPhoneOS16.5.sdk (theos/sdks) + swift_name patch
#   - SwiftRs lib.swift (Brendonovich/swift-rs main)
#   - Apple tool shims (xcrun / libtool / ar / clang wrapper) for cc-rs
#   - Rust aarch64-apple-ios target
#
# All downloads are cached under $HOME/.local/opt/ios so reruns are offline-safe.
set -euo pipefail

IOS_HOME="${HIWARA_IOS_HOME:-$HOME/.local/opt/ios}"
SWIFT_TARBALL="swift-5.8.1-RELEASE-ubuntu22.04.tar.gz"
SWIFT_URL="https://download.swift.org/swift-5.8.1-release/ubuntu2204/${SWIFT_TARBALL}"
SDK_NAME="iPhoneOS16.5.sdk"
SDK_TARBALL="${SDK_NAME}.tar.xz"
SDK_URL_BASE="https://github.com/theos/sdks/releases/download/master-146e41f"
SWIFTRS_URL="https://gh-proxy.com/https://raw.githubusercontent.com/Brendonovich/swift-rs/main/src-swift/lib.swift"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

need() {
  command -v "$1" >/dev/null 2>&1 || {
    echo "[ios] 缺少依赖: $1" >&2
    echo "[ios] 请先安装: sudo apt update && sudo apt install -y curl python3 ca-certificates xz-utils rustup" >&2
    exit 1
  }
}

download() {
  local url="$1" out="$2"
  if [ -s "$out" ]; then
    echo "[ios] 已缓存: $out"
    return 0
  fi
  echo "[ios] 下载: $url"
  if ! curl -fL --retry 2 --max-time 900 -o "$out" "$url"; then
    echo "[ios] 下载失败。若 GitHub 不可达，设置代理或手动放置 $out 后重试。" >&2
    return 1
  fi
}

need curl
need python3
need tar

mkdir -p "$IOS_HOME" "$IOS_HOME/shims" "$IOS_HOME/lib" "$IOS_HOME/sdk" "$IOS_HOME/swift-rs"

# 1. Swift 5.8.1 Linux
if [ ! -x "$IOS_HOME/swift58/usr/bin/swiftc" ]; then
  download "$SWIFT_URL" "$IOS_HOME/$SWIFT_TARBALL"
  mkdir -p "$IOS_HOME/swift58"
  tar -xzf "$IOS_HOME/$SWIFT_TARBALL" -C "$IOS_HOME/swift58" --strip-components=1
fi
SWIFT58="$IOS_HOME/swift58/usr/bin"

# Debian/Ubuntu variants where libncurses.so.6 is provided by libncursesw6 only.
if [ ! -e "$IOS_HOME/lib/libncurses.so.6" ] && [ -e /lib/x86_64-linux-gnu/libncursesw.so.6 ]; then
  ln -sf /lib/x86_64-linux-gnu/libncursesw.so.6 "$IOS_HOME/lib/libncurses.so.6"
fi

# 2. Community iPhoneOS SDK
if [ ! -f "$IOS_HOME/sdk/$SDK_NAME/usr/include/os/object.h" ]; then
  download "$SDK_URL_BASE/$SDK_TARBALL" "$IOS_HOME/$SDK_TARBALL" \
    || download "https://gh-proxy.com/$SDK_URL_BASE/$SDK_TARBALL" "$IOS_HOME/$SDK_TARBALL"
  rm -rf "$IOS_HOME/sdk/$SDK_NAME"
  tar -xJf "$IOS_HOME/$SDK_TARBALL" -C "$IOS_HOME/sdk"
fi
SDK="$IOS_HOME/sdk/$SDK_NAME"

# 3. SwiftRs lib.swift
if [ ! -s "$IOS_HOME/swift-rs/lib.swift" ]; then
  download "$SWIFTRS_URL" "$IOS_HOME/swift-rs/lib.swift" \
    || download "https://raw.githubusercontent.com/Brendonovich/swift-rs/main/src-swift/lib.swift" "$IOS_HOME/swift-rs/lib.swift"
fi

# 4. Patch SDK so Linux swiftc can import Dispatch/os Clang modules
CLANG_INC="$(find "$IOS_HOME/swift58/usr/lib/clang" -maxdepth 2 -type d -name include | head -1)"
python3 "$SCRIPT_DIR/patch_sdk.py" "$SDK" --clang-include "$CLANG_INC"

# 5. Apple-style shims for cc-rs / Xcode-less builds
SHIMS="$IOS_HOME/shims"
for pair in "ar:llvm-ar" "ranlib:llvm-ar" "nm:llvm-nm" "objcopy:llvm-objcopy" \
            "objdump:llvm-objdump" "strip:llvm-strip" "clang:clang" "clang++:clang++"; do
  if [ -e "$SWIFT58/${pair##*:}" ]; then
    ln -sf "$SWIFT58/${pair##*:}" "$SHIMS/${pair%%:*}"
  else
    rm -f "$SHIMS/${pair%%:*}"
  fi
done
printf '#!/bin/sh\nexit 0\n' > "$SHIMS/codesign"
cat > "$SHIMS/xcrun" <<EOF
#!/usr/bin/env bash
SDK="\${SDKROOT:-$SDK}"
case "\$*" in
  *--show-sdk-path*) echo "\$SDK" ;;
  *"-f clang"*) echo "$SWIFT58/clang" ;;
  *"-f ar"*) echo "$SWIFT58/llvm-ar" ;;
  *"-f ld"*) echo "$SWIFT58/ld64.lld" ;;
  *) exit 0 ;;
esac
EOF
cat > "$SHIMS/libtool" <<EOF
#!/usr/bin/env bash
out=""; objs=(); prev=""
for a in "\$@"; do
  if [ "\$prev" = "-o" ]; then out="\$a"; prev="\$a"; continue; fi
  prev="\$a"
  case "\$a" in -*) continue ;; *) objs+=("\$a") ;; esac
done
exec "$SWIFT58/llvm-ar" qc "\$out" "\${objs[@]}"
EOF
cat > "$SHIMS/apple-ios-clang.sh" <<EOF
#!/usr/bin/env bash
set -euo pipefail
IOS_SDK="\${SDKROOT:-$SDK}"
IOS_MIN="\${IPHONEOS_DEPLOYMENT_TARGET:-15.0}"
skip=0; out=()
for a in "\$@"; do
  if [ "\$skip" = 1 ]; then skip=0; continue; fi
  case "\$a" in -arch) skip=1; continue ;; esac
  out+=("\$a")
done
exec "$SWIFT58/clang" -target "arm64-apple-ios\${IOS_MIN}" -isysroot "\$IOS_SDK" "\${out[@]}"
EOF
chmod +x "$SHIMS/codesign" "$SHIMS/xcrun" "$SHIMS/libtool" "$SHIMS/apple-ios-clang.sh"

# 6. Rust iOS target
if [ -x "$HOME/.cargo/bin/rustup" ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi
if command -v rustup >/dev/null 2>&1; then
  rustup target add aarch64-apple-ios
else
  echo "[ios] 注意: 未检测到 rustup，请安装 Rust 后运行: rustup target add aarch64-apple-ios" >&2
fi

cat <<EOF
[ios] 工具链就绪: $IOS_HOME
  Swift : $SWIFT58/swiftc
  SDK   : $SDK
  Shims : $SHIMS
EOF
