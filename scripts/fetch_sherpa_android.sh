#!/usr/bin/env bash
# 下载并安装 sherpa-onnx Android prebuilt .so / 静态库
#
# 跟 rust/Cargo.toml 里的 sherpa-onnx 版本对齐：当前 1.13.2
#
# 用法：
#   scripts/fetch_sherpa_android.sh                              # 默认 arm64-v8a + jniLibs 模式
#   scripts/fetch_sherpa_android.sh --abi arm64-v8a,x86_64
#   scripts/fetch_sherpa_android.sh --version 1.13.2
#   scripts/fetch_sherpa_android.sh --mode static                # 用静态库（设 SHERPA_ONNX_LIB_DIR）
#   scripts/fetch_sherpa_android.sh --dry-run
#   scripts/fetch_sherpa_android.sh --clean                      # 删 jniLibs/ 重下
#
# 两种集成模式：
#   shared (默认)：把 sherpa-onnx 的 prebuilt libsherpa-onnx-c-api.so / libonnxruntime.so
#                  拷到 android/app/src/main/jniLibs/<abi>/，APK 打包时自动包含
#                  cargo-ndk 编译时按 -l 链接 prebuilt .so（轻量）
#   static       ：解压 sherpa-onnx 提供的静态库 (.a) 到工程外，设 SHERPA_ONNX_LIB_DIR
#                  让 sherpa-onnx-sys build.rs 跳过下载直接链接（APK 体积更小但编译慢）

set -euo pipefail

SHERPA_VERSION="1.13.2"
ABIS="arm64-v8a"
MODE="shared"
DRY_RUN=0
CLEAN=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --abi)     ABIS="$2"; shift 2 ;;
        --abi=*)   ABIS="${1#*=}"; shift ;;
        --version) SHERPA_VERSION="$2"; shift 2 ;;
        --mode)    MODE="$2"; shift 2 ;;
        --dry-run) DRY_RUN=1; shift ;;
        --clean)   CLEAN=1; shift ;;
        -h|--help) sed -n '2,21p' "$0"; exit 0 ;;
        *) echo "unknown flag: $1" >&2; exit 2 ;;
    esac
done

if [[ "$MODE" != "shared" && "$MODE" != "static" ]]; then
    echo "ERROR: --mode 必须是 shared 或 static" >&2; exit 2
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
JNI_OUT="$ROOT_DIR/android/app/src/main/jniLibs"
CACHE_DIR="$ROOT_DIR/.cache/sherpa-onnx"
mkdir -p "$CACHE_DIR"

run() { echo "+ $*"; [[ "$DRY_RUN" -eq 0 ]] && "$@"; }

if [[ "$CLEAN" -eq 1 ]]; then
    run rm -rf "$JNI_OUT" "$CACHE_DIR"
    mkdir -p "$CACHE_DIR"
fi

# sherpa-onnx GitHub Releases 的 Android artifact 命名约定：
#   shared 模式: sherpa-onnx-vX.Y.Z-android.tar.bz2  (含全 4 ABI 的 .so)
#   static 模式: sherpa-onnx-vX.Y.Z-android-static.tar.bz2 (含全 4 ABI 的 .a)
case "$MODE" in
    shared) ARCHIVE="sherpa-onnx-v${SHERPA_VERSION}-android.tar.bz2" ;;
    static) ARCHIVE="sherpa-onnx-v${SHERPA_VERSION}-android-static.tar.bz2" ;;
esac
URL="https://github.com/k2-fsa/sherpa-onnx/releases/download/v${SHERPA_VERSION}/${ARCHIVE}"
ARCHIVE_PATH="$CACHE_DIR/$ARCHIVE"

# ─── Step 1: 下载 ───
if [[ ! -f "$ARCHIVE_PATH" ]]; then
    echo "─── 下载 sherpa-onnx v${SHERPA_VERSION} (${MODE}) ───"
    run curl -L --fail --retry 3 -o "$ARCHIVE_PATH.tmp" "$URL"
    run mv "$ARCHIVE_PATH.tmp" "$ARCHIVE_PATH"
else
    echo "─── 缓存命中: $ARCHIVE_PATH ───"
fi

# ─── Step 2: 解压 ───
EXTRACT_DIR="$CACHE_DIR/v${SHERPA_VERSION}-${MODE}"
if [[ ! -d "$EXTRACT_DIR" ]]; then
    run mkdir -p "$EXTRACT_DIR"
    run tar -xjf "$ARCHIVE_PATH" -C "$EXTRACT_DIR" --strip-components=1
fi

# ─── Step 3a (shared): 按 ABI 拷 .so 到 jniLibs/ ───
if [[ "$MODE" == "shared" ]]; then
    IFS=',' read -ra ABI_ARR <<< "$ABIS"
    for abi in "${ABI_ARR[@]}"; do
        SRC_ABI_DIR="$EXTRACT_DIR/jniLibs/$abi"
        if [[ ! -d "$SRC_ABI_DIR" ]]; then
            # 部分 release 把 ABI 放在顶层而非 jniLibs/<abi>
            SRC_ABI_DIR="$EXTRACT_DIR/$abi"
        fi
        if [[ ! -d "$SRC_ABI_DIR" ]]; then
            echo "ERROR: 解压包里找不到 ABI $abi 目录（试过 jniLibs/$abi 和 $abi）" >&2
            echo "实际目录树：" >&2
            ls "$EXTRACT_DIR" >&2 || true
            exit 3
        fi
        DST_ABI_DIR="$JNI_OUT/$abi"
        run mkdir -p "$DST_ABI_DIR"
        # 只拷 .so（不要 .a / 头文件）
        run sh -c "cp \"$SRC_ABI_DIR\"/*.so \"$DST_ABI_DIR/\""
        echo "  $abi: $(ls "$DST_ABI_DIR" 2>/dev/null | tr '\n' ' ')"
    done
    echo ""
    echo "✓ shared 模式完成：sherpa-onnx .so 已部署到 $JNI_OUT/"
    echo "  cargo build 时会按 -l sherpa-onnx-c-api -l onnxruntime 链接"
    echo "  现在可以跑：scripts/build_android.sh --abi $ABIS"
fi

# ─── Step 3b (static): 设 SHERPA_ONNX_LIB_DIR，让 build.rs 跳过下载 ───
if [[ "$MODE" == "static" ]]; then
    IFS=',' read -ra ABI_ARR <<< "$ABIS"
    declare -A ABI_TO_TARGET=(
        ["arm64-v8a"]="aarch64-linux-android"
        ["armeabi-v7a"]="armv7-linux-androideabi"
        ["x86_64"]="x86_64-linux-android"
        ["x86"]="i686-linux-android"
    )
    cat <<EOF

✓ static 模式完成。每个 ABI 用对应 Rust target 时设环境变量：

EOF
    for abi in "${ABI_ARR[@]}"; do
        tgt="${ABI_TO_TARGET[$abi]}"
        STATIC_DIR="$EXTRACT_DIR/$abi"
        echo "  export CARGO_TARGET_${tgt^^//-/_}_LINKER=..."
        echo "  export SHERPA_ONNX_LIB_DIR=\"$STATIC_DIR\""
        echo "  cargo ndk -t $abi build --release --features real-asr,real-tts"
        echo ""
    done
fi
