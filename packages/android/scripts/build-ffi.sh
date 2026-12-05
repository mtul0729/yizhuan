#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
TARGET=${TARGET:-x86_64-linux-android}

case "$TARGET" in
    x86_64-linux-android) ABI=x86_64; CLANG=x86_64-linux-android21-clang ;;
    aarch64-linux-android) ABI=arm64-v8a; CLANG=aarch64-linux-android21-clang ;;
    armv7-linux-androideabi) ABI=armeabi-v7a; CLANG=armv7a-linux-androideabi21-clang ;;
    *) echo "unsupported TARGET: $TARGET" >&2; exit 1 ;;
esac

: "${ANDROID_NDK_HOME:?run inside nix develop .#android}"
TOOLCHAIN="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
ENV_SUFFIX=$(echo "$TARGET" | tr '-' '_')

export "CC_$ENV_SUFFIX=$TOOLCHAIN/$CLANG"
export "AR_$ENV_SUFFIX=$TOOLCHAIN/llvm-ar"
export "CARGO_TARGET_$(echo "$TARGET" | tr '[:lower:]-' '[:upper:]_')_LINKER=$TOOLCHAIN/$CLANG"

cd "$ROOT"
cargo build --release --target "$TARGET" -p train-ffi

JNI_DIR="$ROOT/packages/android/app/src/main/jniLibs/$ABI"
mkdir -p "$JNI_DIR"
cp "$ROOT/target/$TARGET/release/libtrain_ffi.so" "$JNI_DIR/libtrain_ffi.so"

cargo build -p train-ffi
cargo run -p train-ffi --features cli --bin uniffi-bindgen -- \
    generate --library "$ROOT/target/debug/libtrain_ffi.so" \
    --language kotlin \
    --out-dir "$ROOT/packages/android/app/build/generated/uniffi"

echo "built $JNI_DIR/libtrain_ffi.so"
echo "generated $ROOT/packages/android/app/build/generated/uniffi/uniffi/train_ffi/train_ffi.kt"
