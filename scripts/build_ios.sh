#!/usr/bin/env bash
# iOS 构建骨架（仅 macOS + Xcode 可跑）
#
# 用法：
#   scripts/build_ios.sh                # release，aarch64-apple-ios（真机）
#   scripts/build_ios.sh --simulator    # x86_64-apple-ios + aarch64-apple-ios-sim
#   scripts/build_ios.sh --dry-run
#
# 前置：
#   rustup target add aarch64-apple-ios x86_64-apple-ios aarch64-apple-ios-sim
#   sudo gem install cocoapods       # 或 brew install cocoapods
#   Xcode + Command Line Tools 已装
#   flutter SDK 在 PATH
#
# 输出：
#   - rust/target/aarch64-apple-ios/release/libvoice_translator_rust.a
#   - ios/Runner/libvoice_translator_rust.a   （由 lipo 合并 / 直链）
#   - build/ios/iphoneos/Runner.app

set -euo pipefail

# ─── 默认参数 ───
TARGETS_DEVICE=("aarch64-apple-ios")
TARGETS_SIM=("aarch64-apple-ios-sim" "x86_64-apple-ios")
TARGETS=("${TARGETS_DEVICE[@]}")
DRY_RUN=0
FLUTTER_BUILD_MODE="--release"
RUST_PROFILE="--release"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --simulator)
            TARGETS=("${TARGETS_SIM[@]}"); shift ;;
        --debug)
            FLUTTER_BUILD_MODE="--debug"
            RUST_PROFILE=""
            shift ;;
        --dry-run)
            DRY_RUN=1; shift ;;
        -h|--help)
            sed -n '2,15p' "$0"; exit 0 ;;
        *)
            echo "unknown flag: $1" >&2; exit 2 ;;
    esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
RUST_DIR="$ROOT_DIR/rust"
IOS_LIBS_OUT="$ROOT_DIR/ios/Runner"

run() {
    echo "+ $*"
    if [[ "$DRY_RUN" -eq 0 ]]; then
        "$@"
    fi
}

echo "─── voice-translator iOS build ───"
echo "  ROOT:       $ROOT_DIR"
echo "  Targets:    ${TARGETS[*]}"
echo "  Dry run:    $DRY_RUN"
echo ""

# ─── Step 0: 检查 sherpa-onnx xcframework 是否就位 ───
if [[ ! -d "$ROOT_DIR/ios/Frameworks/sherpa-onnx.xcframework" ]]; then
    echo "─── sherpa-onnx xcframework 未就位，运行 fetch_sherpa_ios.sh ───"
    run "$SCRIPT_DIR/fetch_sherpa_ios.sh"
fi

# ─── Step 1: cargo build 每个 target 的静态库 ───
LIBS=()
for tgt in "${TARGETS[@]}"; do
    echo "─── cargo build: $tgt ───"
    if [[ -n "$RUST_PROFILE" ]]; then
        (cd "$RUST_DIR" && run cargo build --target "$tgt" $RUST_PROFILE)
        LIBS+=("$RUST_DIR/target/$tgt/release/libvoice_translator_rust.a")
    else
        (cd "$RUST_DIR" && run cargo build --target "$tgt")
        LIBS+=("$RUST_DIR/target/$tgt/debug/libvoice_translator_rust.a")
    fi
done

# ─── Step 2: lipo 合并成 universal 静态库 ───
echo "─── lipo merge → libvoice_translator_rust.a ───"
mkdir -p "$IOS_LIBS_OUT"
if [[ ${#LIBS[@]} -gt 1 ]]; then
    run lipo -create "${LIBS[@]}" -output "$IOS_LIBS_OUT/libvoice_translator_rust.a"
else
    run cp "${LIBS[0]}" "$IOS_LIBS_OUT/libvoice_translator_rust.a"
fi

# ─── Step 3: pod install ───
echo "─── pod install ───"
(cd "$ROOT_DIR/ios" && run pod install --repo-update)

# ─── Step 4: flutter build ios ───
echo "─── flutter build ios ───"
cd "$ROOT_DIR"
if [[ "${TARGETS[0]}" == *"sim"* || "${TARGETS[0]}" == "x86_64-apple-ios" ]]; then
    run flutter build ios "$FLUTTER_BUILD_MODE" --simulator --no-codesign
else
    run flutter build ios "$FLUTTER_BUILD_MODE" --no-codesign
fi

echo ""
echo "✓ done. Open ios/Runner.xcworkspace in Xcode to sign & archive."
