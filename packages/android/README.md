# Android 离线客户端

原生 Android 壳直接调用 Rust 核心，不经过本地 HTTP 服务。应用默认不带任何
真实时刻表数据；首次使用时由用户选择朋友分享的完整数据包目录，导入后可离线
搜索。应用没有网络权限，也不包含账号、同步或遥测。

## 构建

默认构建是零数据 APK，适合分发或自建仓库：

```bash
nix develop .#android --command bash -lc '
  nix shell nixpkgs#rustup nixpkgs#gcc nixpkgs#gradle -c bash -lc "
    TARGET=x86_64-linux-android packages/android/scripts/build-ffi.sh
    cd packages/android && gradle :app:assembleDebug
  "
'
```

真机优先使用 `arm64-v8a`：

```bash
TARGET=aarch64-linux-android packages/android/scripts/build-ffi.sh
```

`build-ffi.sh` 交叉编译 `train-ffi`、生成 Kotlin 绑定，并把 `.so` 放到
`app/src/main/jniLibs/<abi>/`。`jniLibs/`、`build/` 和生成的 Kotlin 绑定都是
构建产物，不提交。

## 数据

公开构建不打包 `data/base`，也不生成或打包 `snapshots.db`。安装后点击
“导入数据包”，选择包含 `state/` 和 `base/` 的完整数据包目录即可。

仅在内部冒烟时，可以把数据目录显式传给 Gradle：

```bash
gradle :app:assembleDebug -PdataDir=/tmp/android-smoke-data
```

该选项会把 `base/` 白名单文件放进 APK，只用于本机测试，不得用于公开分发。
需要连运行态快照一起冒烟时显式加 `-PincludeRuntimeDb=true`；该选项同样不得
用于可分发 APK。

## 安装与验证

```bash
adb install -r packages/android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n com.yizhuan.mobile/.MainActivity
```

首次安装应显示“尚未导入数据”。导入完整数据包后状态变为“数据已就绪”，
输入出发站和目的站即可查询；乘车日期可留空。查询结果来自本地 Rust 核心。

构建后核对 APK：

```bash
unzip -l packages/android/app/build/outputs/apk/debug/app-debug.apk |
  rg 'snapshots\\.db|assets/|libtrain_ffi'
```

零数据构建不应出现 `assets/base/` 或 `snapshots.db`。

## 范围

- 只覆盖离线搜索、完整数据包导入和本机数据状态。
- 不接在线查询、账号、同步或自动后台拉取。
- 后续 P1 再处理可复现 release 构建、ABI 分包和 F-Droid 自建仓库。
