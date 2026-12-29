#!/bin/bash
# 打一份给别人下载的 zip：同时支持 Apple 芯片和 Intel，并去掉编译时留下的本机路径。
#
# 用法：bash scripts/release-macos.sh   → 产物在 release/PasteLingo-<版本>.zip
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(node -p "require('./package.json').version")
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/src-tauri/target/release-zip}"
APP="$CARGO_TARGET_DIR/universal-apple-darwin/release/bundle/macos/PasteLingo.app"
BIN="$APP/Contents/MacOS/paste-lingo"
ZIP="release/PasteLingo-$VERSION.zip"

# Rust 会把源码的绝对路径写进程序（报错时用），里面有本机用户名
export RUSTFLAGS="--remap-path-prefix=$PWD=pastelingo --remap-path-prefix=$HOME=home"
export CFLAGS="-ffile-prefix-map=$HOME=home"

rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null 2>&1
npx tauri build --bundles app --target universal-apple-darwin
bash scripts/sign-macos.sh "$APP"

if grep -aq "$HOME" "$BIN"; then
  echo "程序里还有本机路径 ${HOME}，已停止" >&2
  exit 1
fi
[ "$(lipo -archs "$BIN" | wc -w)" -eq 2 ] || { echo "没有同时包含两种芯片" >&2; exit 1; }
# SDK 太老时 build.rs 会跳过苹果翻译，发布的版本不能少
for arch in arm64 x86_64; do
  otool -arch "$arch" -L "$BIN" | grep -q 'Translation.framework.*weak' ||
    { echo "$arch 缺少苹果翻译" >&2; exit 1; }
done

mkdir -p release
rm -f "$ZIP"
ditto -c -k --keepParent "$APP" "$ZIP"   # 用 ditto 才能完整保留签名
echo "已打包：${ZIP}（$(du -h "$ZIP" | cut -f1 | xargs)）"
shasum -a 256 "$ZIP"
