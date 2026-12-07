#!/usr/bin/env bash
# 在临时 worktree 中校验当前暂存改动，复用主仓库的 target/ 与 node_modules。
# 用途：并发会话的未提交改动挡住检查时，仍能验证自己的切片，且不产生第二份
# Rust 构建产物。只读取主 worktree，不 stage、不修、不回滚别人的文件。
set -euo pipefail

main=$(git rev-parse --show-toplevel)
cd "$main"

if [[ -z "$(git diff --cached --name-only)" ]]; then
  echo "没有暂存文件；先 git add 要验证的改动。" >&2
  exit 2
fi

dir=$(mktemp -d "${TMPDIR:-/tmp}/yizhuan-verify.XXXXXX")
cleanup() {
  git -C "$main" worktree remove --force "$dir" >/dev/null 2>&1 || rm -rf "$dir"
}
trap cleanup EXIT

git worktree add --detach "$dir" HEAD >/dev/null
git diff --cached --binary | git -C "$dir" apply --index -

# 生成数据等 ignored 文件不在 HEAD；从主 worktree 复制，保持数据行为一致。
while IFS= read -r -d '' rel; do
  [[ -e "$dir/$rel" ]] && continue
  mkdir -p "$dir/$(dirname "$rel")"
  cp -a "$main/$rel" "$dir/$rel"
done < <(git -C "$main" ls-files --others --ignored --exclude-standard -z -- data)

# 依赖目录直接软链复用，不复制。
[[ -d "$main/node_modules" ]] && ln -s "$main/node_modules" "$dir/node_modules"
for nm in "$main"/packages/*/node_modules; do
  [[ -d "$nm" ]] || continue
  rel=${nm#"$main"/}
  mkdir -p "$dir/$(dirname "$rel")"
  ln -s "$nm" "$dir/$rel"
done

export CARGO_TARGET_DIR="$main/target"
cd "$dir"
bash scripts/check.sh staged
