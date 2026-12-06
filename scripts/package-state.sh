#!/usr/bin/env bash
#
# 从本机状态库导出某个基线日，并压成可发布的独立种子包。
#
# 用法：scripts/package-state.sh [YYYY-MM-DD] [输出目录]
# 默认输出：artifacts/yizhuan-state-<date>.tar.gz 与同名 .sha256

set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
DATE=${1:-$(date +%F)}
OUT_DIR=${2:-"$ROOT/artifacts"}
NAME="yizhuan-state-$DATE"
OUT="$OUT_DIR/$NAME.tar.gz"

mkdir -p "$OUT_DIR"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

cd "$ROOT"
if command -v cargo >/dev/null 2>&1; then
  CARGO=(cargo)
elif command -v nix >/dev/null 2>&1; then
  CARGO=(nix develop --command cargo)
else
  echo "需要 cargo，或可用的 nix develop 环境" >&2
  exit 1
fi

echo "导出种子：$DATE" >&2
"${CARGO[@]}" run --quiet -p train-cli -- data export \
  --profile seed \
  --date "$DATE" \
  --out "$TMP/state" \
  --force >/dev/null

tar -C "$TMP" -cf - state | gzip -9 > "$OUT"
(
  cd "$OUT_DIR"
  sha256sum "$NAME.tar.gz" > "$NAME.tar.gz.sha256"
)

echo "已生成：$OUT"
echo "SHA-256：$(cut -d' ' -f1 "$OUT.sha256")"
