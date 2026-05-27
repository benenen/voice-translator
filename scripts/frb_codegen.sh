#!/usr/bin/env bash
# flutter_rust_bridge codegen — 从 rust/src/api.rs 生成 lib/services/frb_generated.dart
#
# 用法：
#   scripts/frb_codegen.sh                 # 一次性生成
#   scripts/frb_codegen.sh --watch         # 监听文件变化自动重生成（开发用）
#   scripts/frb_codegen.sh --dry-run
#   scripts/frb_codegen.sh --install       # 装/更新 codegen 工具
#
# 前置：
#   cargo install flutter_rust_bridge_codegen --version ^2.0   （--install 自动跑）
#   pubspec.yaml 已加 flutter_rust_bridge: ^2.0.0
#   配置见 flutter_rust_bridge.yaml

set -euo pipefail

DRY_RUN=0
WATCH=0
INSTALL=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --watch)
            WATCH=1; shift ;;
        --dry-run)
            DRY_RUN=1; shift ;;
        --install)
            INSTALL=1; shift ;;
        -h|--help)
            sed -n '2,12p' "$0"; exit 0 ;;
        *)
            echo "unknown flag: $1" >&2; exit 2 ;;
    esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

run() {
    echo "+ $*"
    if [[ "$DRY_RUN" -eq 0 ]]; then
        "$@"
    fi
}

cd "$ROOT_DIR"

# ─── 安装 / 检查 codegen 工具 ───
if [[ "$INSTALL" -eq 1 ]]; then
    run cargo install flutter_rust_bridge_codegen --version '^2.0' --locked
fi

if ! command -v flutter_rust_bridge_codegen >/dev/null 2>&1; then
    if [[ "$DRY_RUN" -eq 0 ]]; then
        echo "✗ flutter_rust_bridge_codegen not found." >&2
        echo "  run: scripts/frb_codegen.sh --install" >&2
        exit 127
    else
        echo "(dry-run) would fail — flutter_rust_bridge_codegen not in PATH"
    fi
fi

# ─── 执行 codegen ───
echo "─── flutter_rust_bridge_codegen generate ───"
echo "  config: $ROOT_DIR/flutter_rust_bridge.yaml"
echo "  rust:   crate::api  (rust/src/api.rs)"
echo "  dart:   lib/services/frb_generated.dart"
echo ""

if [[ "$WATCH" -eq 1 ]]; then
    run flutter_rust_bridge_codegen generate --watch
else
    run flutter_rust_bridge_codegen generate
fi

# ─── 跑 flutter pub get 确保新增 import 解析 ───
if [[ "$DRY_RUN" -eq 0 && "$WATCH" -eq 0 ]]; then
    if command -v flutter >/dev/null 2>&1; then
        run flutter pub get
    else
        echo "(skip) flutter not in PATH — 自己跑 'flutter pub get' 完成 Dart 端绑定"
    fi
fi

echo ""
echo "✓ codegen done."
echo ""
echo "下一步（切到真实桥接）：见 docs/frb_integration.md § 切到真实桥接"
echo ""
echo "  1. lib/services/bridge.dart 取消注释:"
echo "       import 'frb_generated.dart' as frb;"
echo "  2. 改 _createImpl 返回 _FrbBridgeImpl()"
echo "  3. 取消 _FrbBridgeImpl 整段注释"
echo "  4. flutter analyze && flutter run"
