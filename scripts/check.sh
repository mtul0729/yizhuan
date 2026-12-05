#!/usr/bin/env bash
set -euo pipefail

mode="${1:-staged}"
case "$mode" in
  staged|full) ;;
  *)
    printf 'usage: %s [staged|full]\n' "$0" >&2
    exit 2
    ;;
esac

files=()
if [[ "$mode" == "staged" ]]; then
  mapfile -t files < <(git diff --cached --name-only)
  git diff --cached --check
  if (( ${#files[@]} == 0 )); then
    echo "没有暂存文件，跳过检查。"
    exit 0
  fi
else
  git diff --check
fi

ts_changed=0
ts_all=0
ts_dirs=()
rust_changed=0
rust_all=0
rust_crates=()

if [[ "$mode" == "full" ]]; then
  ts_changed=1
  ts_all=1
  rust_changed=1
  rust_all=1
else
  for file in "${files[@]}"; do
    case "$file" in
      package.json|tsconfig.base.json|bun.lock|packages/core/*|packages/data-manifest/*)
        ts_changed=1
        ts_all=1
        ;;
      packages/ui-web/*)
        ts_changed=1
        ts_dirs+=("packages/ui-web/test")
        ;;
      packages/cli/*)
        ts_changed=1
        ts_dirs+=("packages/cli/test")
        ;;
      packages/*)
        ts_changed=1
        ts_all=1
        ;;
    esac
    case "$file" in
      crates/*|Cargo.toml|Cargo.lock|flake.nix|flake.lock)
        rust_changed=1
        ;;
    esac
    case "$file" in
      Cargo.toml|Cargo.lock|flake.nix|flake.lock)
        rust_all=1
        ;;
    esac
    case "$file" in
      crates/*/*)
        crate="${file#crates/}"
        crate="${crate%%/*}"
        if [[ -f "crates/$crate/Cargo.toml" ]]; then
          rust_crates+=("$crate")
          case "$crate" in
            train-core|train-host) rust_all=1 ;;
          esac
        else
          rust_all=1
        fi
        ;;
      crates/*)
        rust_all=1
        ;;
    esac
  done
fi

if (( ts_changed )); then
  echo "==> bun run typecheck"
  bun run typecheck
  if (( ts_all )); then
    echo "==> bun test"
    bun test
  else
    mapfile -t ts_dirs < <(printf '%s\n' "${ts_dirs[@]}" | sort -u)
    echo "==> bun test ${ts_dirs[*]}"
    bun test "${ts_dirs[@]}"
  fi
fi

if (( rust_changed )); then
  echo "==> cargo fmt --all -- --check"
  nix develop --command cargo fmt --all -- --check
  echo "==> cargo clippy --workspace --all-targets -- -D warnings"
  nix develop --command cargo clippy --workspace --all-targets -- -D warnings

  cargo_test=(test)
  if (( rust_all )); then
    cargo_test+=(--workspace)
  else
    mapfile -t rust_crates < <(printf '%s\n' "${rust_crates[@]}" | sort -u)
    for crate in "${rust_crates[@]}"; do
      cargo_test+=(-p "$crate")
    done
  fi
  echo "==> cargo ${cargo_test[*]}"
  nix develop --command cargo "${cargo_test[@]}"
fi
