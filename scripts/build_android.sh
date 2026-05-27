#!/usr/bin/env bash
# 一键 Android 构建：cargo-ndk 生成 .so → flutter build apk
#
# 用法：
#   scripts/build_android.sh                       # release，arm64-v8a
#   scripts/build_android.sh --abi arm64-v8a,x86_64
#   scripts/build_android.sh --debug               # debug APK
#   scripts/build_android.sh --dry-run             # 只打印命令不执行
#   scripts/build_android.sh --skip-rust           # 复用已有 .so
#
# 前置：
#   cargo install cargo-ndk
#   rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
#   ANDROID_NDK_HOME / ANDROID_HOME 已设置
#   flutter SDK 在 PATH
#   scripts/fetch_sherpa_android.sh  → 准备好 sherpa-onnx prebuilt .so (jniLibs/)

set -euo pipefail

# ─── 默认参数 ───
ABIS_DEFAULT="arm64-v8a"
ABIS="$ABIS_DEFAULT"
BUILD_TYPE="release"
DRY_RUN=0
SKIP_RUST=0
RUST_PROFILE="--release"
FLUTTER_BUILD_MODE="--release"

# ─── 解析 flags ───
while [[ $# -gt 0 ]]; do
    case "$1" in
        --abi)
            ABIS="$2"; shift 2 ;;
        --abi=*)
            ABIS="${1#*=}"; shift ;;
        --debug)
            BUILD_TYPE="debug"
            RUST_PROFILE=""             # 默认 dev profile
            FLUTTER_BUILD_MODE="--debug"
            shift ;;
        --dry-run)
            DRY_RUN=1; shift ;;
        --skip-rust)
            SKIP_RUST=1; shift ;;
        -h|--help)
            sed -n '2,12p' "$0"; exit 0 ;;
        *)
            echo "unknown flag: $1" >&2; exit 2 ;;
    esac
done

# ─── 路径定位 ───
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
RUST_DIR="$ROOT_DIR/rust"
JNI_OUT="$ROOT_DIR/android/app/src/main/jniLibs"

run() {
    echo "+ $*"
    if [[ "$DRY_RUN" -eq 0 ]]; then
        "$@"
    fi
}

echo "─── voice-translator Android build ───"
echo "  ROOT:       $ROOT_DIR"
echo "  ABIs:       $ABIS"
echo "  Build type: $BUILD_TYPE"
echo "  Dry run:    $DRY_RUN"
echo "  Skip Rust:  $SKIP_RUST"
echo ""

# ─── Step 0: 检查 sherpa-onnx prebuilt .so 是否就位 ───
NEED_FETCH=0
IFS=',' read -ra _CHECK_ABIS <<< "$ABIS"
for abi in "${_CHECK_ABIS[@]}"; do
    if [[ ! -f "$JNI_OUT/$abi/libsherpa-onnx-c-api.so" && ! -f "$JNI_OUT/$abi/libonnxruntime.so" ]]; then
        NEED_FETCH=1
        break
    fi
done
if [[ "$NEED_FETCH" -eq 1 ]]; then
    echo "─── sherpa-onnx prebuilt 未就位，运行 fetch_sherpa_android.sh ───"
    run "$SCRIPT_DIR/fetch_sherpa_android.sh" --abi "$ABIS"
fi

# ─── Step 1: cargo-ndk → 每 ABI 一个 .so ───
if [[ "$SKIP_RUST" -eq 0 ]]; then
    IFS=',' read -ra ABI_ARR <<< "$ABIS"
    for abi in "${ABI_ARR[@]}"; do
        echo "─── cargo-ndk: $abi ───"
        # shellcheck disable=SC2086
        if [[ -n "$RUST_PROFILE" ]]; then
            (cd "$RUST_DIR" && run cargo ndk -t "$abi" -o "$JNI_OUT" build $RUST_PROFILE)
        else
            (cd "$RUST_DIR" && run cargo ndk -t "$abi" -o "$JNI_OUT" build)
        fi
    done
else
    echo "─── skip cargo-ndk (--skip-rust) ───"
fi

# ─── Step 2: flutter build apk ───
echo "─── flutter build apk ───"
# 把 ABIs 转换成 flutter --target-platform 友好的格式
declare -A ABI_TO_PLATFORM=(
    ["arm64-v8a"]="android-arm64"
    ["armeabi-v7a"]="android-arm"
    ["x86_64"]="android-x64"
    ["x86"]="android-x86"
)
PLATFORMS=""
IFS=',' read -ra ABI_ARR <<< "$ABIS"
for abi in "${ABI_ARR[@]}"; do
    p="${ABI_TO_PLATFORM[$abi]:-}"
    [[ -n "$p" ]] && PLATFORMS="${PLATFORMS:+$PLATFORMS,}$p"
done

cd "$ROOT_DIR"
# preBuild 的 cargoBuildAll 已经跑过了，下面再传 -PskipCargoBuild=true 防止重复
FLUTTER_ARGS=(build apk "$FLUTTER_BUILD_MODE" --target-platform "$PLATFORMS" "-Pandroid.useAndroidX=true")
if [[ "$SKIP_RUST" -eq 0 ]]; then
    FLUTTER_ARGS+=("-PskipCargoBuild=true")
fi
run flutter "${FLUTTER_ARGS[@]}"

echo ""
echo "✓ done. APK at: build/app/outputs/flutter-apk/app-${BUILD_TYPE}.apk"
