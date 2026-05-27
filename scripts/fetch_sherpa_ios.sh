#!/usr/bin/env bash
# 下载并安装 sherpa-onnx iOS xcframework
#
# 跟 rust/Cargo.toml 里的 sherpa-onnx 版本对齐：当前 1.13.2
#
# 用法：
#   scripts/fetch_sherpa_ios.sh                          # 默认 1.13.2
#   scripts/fetch_sherpa_ios.sh --version 1.13.2
#   scripts/fetch_sherpa_ios.sh --dry-run
#   scripts/fetch_sherpa_ios.sh --clean
#
# 产物：
#   ios/Frameworks/sherpa-onnx.xcframework/    供 Podfile 引用
#   .cache/sherpa-onnx-ios/                    下载缓存
#
# 后续：
#   1. 装好后取消 ios/Podfile 中 `pod 'sherpa-onnx', :path => ...` 那行注释
#   2. cd ios && pod install
#   3. Xcode 打开 Runner.xcworkspace 跑

set -euo pipefail

SHERPA_VERSION="1.13.2"
DRY_RUN=0
CLEAN=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --version) SHERPA_VERSION="$2"; shift 2 ;;
        --dry-run) DRY_RUN=1; shift ;;
        --clean)   CLEAN=1; shift ;;
        -h|--help) sed -n '2,18p' "$0"; exit 0 ;;
        *) echo "unknown flag: $1" >&2; exit 2 ;;
    esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
FRAMEWORK_DIR="$ROOT_DIR/ios/Frameworks"
CACHE_DIR="$ROOT_DIR/.cache/sherpa-onnx-ios"
mkdir -p "$CACHE_DIR" "$FRAMEWORK_DIR"

run() { echo "+ $*"; [[ "$DRY_RUN" -eq 0 ]] && "$@"; }

if [[ "$CLEAN" -eq 1 ]]; then
    run rm -rf "$FRAMEWORK_DIR" "$CACHE_DIR"
    mkdir -p "$FRAMEWORK_DIR" "$CACHE_DIR"
fi

ARCHIVE="sherpa-onnx-v${SHERPA_VERSION}-ios.xcframework.zip"
URL="https://github.com/k2-fsa/sherpa-onnx/releases/download/v${SHERPA_VERSION}/${ARCHIVE}"
ARCHIVE_PATH="$CACHE_DIR/$ARCHIVE"

# ─── Step 1: 下载 ───
if [[ ! -f "$ARCHIVE_PATH" ]]; then
    echo "─── 下载 sherpa-onnx iOS xcframework v${SHERPA_VERSION} ───"
    run curl -L --fail --retry 3 -o "$ARCHIVE_PATH.tmp" "$URL"
    run mv "$ARCHIVE_PATH.tmp" "$ARCHIVE_PATH"
else
    echo "─── 缓存命中: $ARCHIVE_PATH ───"
fi

# ─── Step 2: 解压到 ios/Frameworks/ ───
echo "─── 解压到 $FRAMEWORK_DIR ───"
TARGET="$FRAMEWORK_DIR/sherpa-onnx.xcframework"
run rm -rf "$TARGET"
run unzip -q "$ARCHIVE_PATH" -d "$FRAMEWORK_DIR"
# zip 内顶层目录命名可能是 sherpa-onnx.xcframework 或带版本号
if [[ ! -d "$TARGET" ]]; then
    # 找第一个 *.xcframework 目录并重命名
    FOUND=$(find "$FRAMEWORK_DIR" -maxdepth 2 -type d -name "*.xcframework" | head -1 || true)
    if [[ -n "$FOUND" && "$FOUND" != "$TARGET" ]]; then
        run mv "$FOUND" "$TARGET"
    fi
fi

if [[ ! -d "$TARGET" ]]; then
    echo "ERROR: 解压后未找到 sherpa-onnx.xcframework" >&2
    exit 3
fi

cat <<EOF

✓ iOS xcframework 安装完成: $TARGET

后续步骤：
  1. 编辑 ios/Podfile，取消下面这行的注释：
       pod 'sherpa-onnx', :path => 'Frameworks/sherpa-onnx.xcframework'

  2. 如果用静态库链接（推荐 release）：
       cd ios && pod install --repo-update
       # 或：flutter clean && cd ios && pod install

  3. 把 ios/Frameworks/sherpa-onnx.xcframework 拖到 Xcode
     Runner target → General → Frameworks, Libraries, and Embedded Content
     设为 "Do Not Embed"（静态）或 "Embed & Sign"（动态）

  4. voice_translator_rust 静态库由 scripts/build_ios.sh 用 cargo + lipo
     合并 aarch64-apple-ios + x86_64-apple-ios-sim 后由 Xcode 工程链接

  5. 跑：scripts/build_ios.sh
EOF
