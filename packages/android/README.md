# Android FFI 冒烟壳

只验证 Android 直接调用 Rust 核心：离线搜索与快照读取，不经过本地 HTTP
服务，也不包含产品界面。

## 构建

```bash
nix develop .#android --command bash -lc '
  nix shell nixpkgs#rustup nixpkgs#gcc nixpkgs#gradle -c bash -lc "
    TARGET=x86_64-linux-android packages/android/scripts/build-ffi.sh
    cd packages/android && gradle :app:assembleDebug
  "
'
```

`build-ffi.sh` 交叉编译 `train-ffi`、生成 Kotlin 绑定，并把 `.so` 放到
`app/src/main/jniLibs/<abi>/`。Gradle 只把 `dataFiles.ts` 中 `bundled` 角色的
文件暂存到 `generated/dataAssets`，APK 首次启动时复制到应用私有目录。
`snapshots.db` 与运行态文件默认不会进入 APK。

需要非空快照冒烟时，可以把临时数据目录传给 Gradle：

```bash
gradle :app:assembleDebug -PdataDir=/tmp/android-smoke-data
```

该目录下同样要有 `base/`。默认只打包基础数据；需要非空快照冒烟时显式加
`-PincludeRuntimeDb=true`，该选项仅供内部测试，不得用于可分发 APK。

## 安装与冒烟

```bash
adb install -r packages/android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n com.yizhuan.mobile/.MainActivity
adb logcat -d -s TrainFfiSmoke
```

界面与 logcat 应显示搜索候选数、旅程数量和快照记录数。`data/base/snapshots.db`
是本地运行数据，没有被 Git 跟踪；干净克隆上快照记录数可能为 0，但仍会走完
FFI 调用。

## 范围

- 只覆盖 `TrainFfi.search`、`snapshotWindow`、`nearestSnapshot`。
- 不接在线、账号、同步或新协议字段。
- `jniLibs`、`build/` 和生成的 Kotlin 绑定都是构建产物，不提交。
