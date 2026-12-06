#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
TARGET=${TARGET:-aarch64-linux-android}

case "$TARGET" in
    aarch64-linux-android) ABI=arm64-v8a ;;
    x86_64-linux-android) ABI=x86_64 ;;
    armv7-linux-androideabi) ABI=armeabi-v7a ;;
    *) echo "unsupported TARGET: $TARGET" >&2; exit 1 ;;
esac

: "${YIZHUAN_VERSION_NAME:?set YIZHUAN_VERSION_NAME, for example 0.1.0}"
: "${YIZHUAN_VERSION_CODE:?set YIZHUAN_VERSION_CODE to a positive integer}"
: "${YIZHUAN_ANDROID_KEYSTORE:?set YIZHUAN_ANDROID_KEYSTORE to the release keystore path}"
: "${YIZHUAN_ANDROID_STORE_PASSWORD:?set YIZHUAN_ANDROID_STORE_PASSWORD}"
: "${YIZHUAN_ANDROID_KEY_ALIAS:?set YIZHUAN_ANDROID_KEY_ALIAS}"
: "${YIZHUAN_ANDROID_KEY_PASSWORD:?set YIZHUAN_ANDROID_KEY_PASSWORD}"

rm -rf "$ROOT/packages/android/app/src/main/jniLibs"
TARGET="$TARGET" "$ROOT/packages/android/scripts/build-ffi.sh"

cd "$ROOT/packages/android"
gradle :app:assembleRelease -PandroidAbi="$ABI"

APK=$(find app/build/outputs/apk/release -maxdepth 1 -name '*.apk' -print -quit)
if [[ -z "$APK" ]]; then
    echo "release APK 未生成" >&2
    exit 1
fi

if jar tf "$APK" | grep -Eq '^assets/base/|snapshots\.db$'; then
    echo "release APK 含有数据资产，拒绝发布：$APK" >&2
    exit 1
fi

if command -v apksigner >/dev/null 2>&1; then
    apksigner verify "$APK"
elif [[ -n "${ANDROID_HOME:-}" ]]; then
    APKSIGNER=$(find -L "$ANDROID_HOME/build-tools" -name apksigner -print -quit)
    if [[ -n "$APKSIGNER" ]]; then
        "$APKSIGNER" verify "$APK"
    fi
fi

echo "built $APK"
