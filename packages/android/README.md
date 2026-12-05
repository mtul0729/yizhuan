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
`app/src/main/jniLibs/<abi>/`。`data/base` 通过 Gradle assets 只读引用仓库
根目录的数据，APK 首次启动时复制到应用私有目录。

需要非空快照冒烟时，可以把临时数据目录传给 Gradle：

```bash
gradle :app:assembleDebug -PdataDir=/tmp/android-smoke-data
```

该目录下同样要有 `base/`；里面的 `snapshots.db` 可以是测试库。

## 安装与冒烟

```bash
adb install -r packages/android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n com.traintransfer.mobile/.MainActivity
adb logcat -d -s TrainFfiSmoke
```

界面与 logcat 应显示搜索候选数、旅程数量和快照记录数。`data/base/snapshots.db`
是本地运行数据，没有被 Git 跟踪；干净克隆上快照记录数可能为 0，但仍会走完
FFI 调用。

## 范围

- 只覆盖 `TrainFfi.search`、`snapshotWindow`、`nearestSnapshot`。
- 不接在线、账号、同步或新协议字段。
- `jniLibs`、`build/` 和生成的 Kotlin 绑定都是构建产物，不提交。
