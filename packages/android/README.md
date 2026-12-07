# Android 离线客户端

> **状态：一次性发布，已冻结（2026-12-07）。** 这里只保留最后一次公开 APK 的
> 源码和构建说明；F-Droid 上架暂停，不再计划功能更新、兼容性适配或持续发布。
> 日常使用请走 CLI + agent skill，见仓库根目录的 README。

公开 APK：
[`yizhuan-0.1.24-arm64-v8a.apk`](https://github.com/mtul0729/yizhuan/releases/download/android-v0.1.24/yizhuan-0.1.24-arm64-v8a.apk)

- versionName `0.1.24`，versionCode `25`；
- 仅 `arm64-v8a`，minSdk 24（Android 7.0+）；
- APK SHA-256：`619487832d1b0a850a8846431beb367825222e900c4ed8b9ebb202b75390403e`；
- 签名证书 SHA-256：`79:07:DC:01:7A:B2:13:35:E5:21:13:34:36:A9:83:8C:07:EF:8D:4F:F5:61:4D:28:2D:10:4B:EC:BF:7B:0E:CA`。

下载后可以核对哈希和签名：

```bash
sha256sum yizhuan-0.1.24-arm64-v8a.apk
apksigner verify --print-certs yizhuan-0.1.24-arm64-v8a.apk
```

如果安装过其他签名的测试版，需要先卸载再安装本次 APK。

原生 Android 壳直接调用 Rust 核心，不经过本地 HTTP 服务。应用默认不带任何
真实时刻表数据；首次使用时由用户选择朋友分享的完整数据包目录，导入后可离线
搜索。应用不内置任何上游数据地址，也不在后台自动拉取；只有用户保存数据源
地址、显式点击“从数据源更新”，或在结果卡点击“查余票”时才会发起网络请求。
仓库根目录 README 的“数据源”一节有一份可直接复制的 `source.json`。应用不包含
账号、遥测或后台自动拉取。

## 构建

默认构建是零数据 APK，适合本机验证；公开分发只使用上面的一次性 release：

```bash
nix develop .#android --command bash -lc '
  TARGET=x86_64-linux-android packages/android/scripts/build-ffi.sh
  cd packages/android && gradle :app:assembleDebug
'
```

真机优先使用 `arm64-v8a`：

```bash
TARGET=aarch64-linux-android packages/android/scripts/build-ffi.sh
```

`build-ffi.sh` 交叉编译 `train-ffi`、生成 Kotlin 绑定，并把 `.so` 放到
`app/src/main/jniLibs/<abi>/`。`jniLibs/`、`build/` 和生成的 Kotlin 绑定都是
构建产物，不提交。

## Release 构建

release 构建必须由外部提供签名密钥和单调递增的版本号，密钥不进入仓库：

```bash
export YIZHUAN_VERSION_NAME=0.1.0
export YIZHUAN_VERSION_CODE=1
export YIZHUAN_ANDROID_KEYSTORE=/path/to/release.jks
export YIZHUAN_ANDROID_STORE_PASSWORD=...
export YIZHUAN_ANDROID_KEY_ALIAS=...
export YIZHUAN_ANDROID_KEY_PASSWORD=...
packages/android/scripts/build-release.sh
```

脚本默认只构建 `arm64-v8a`，会清理旧的 `jniLibs/`，生成的 APK 位于
`app/build/outputs/apk/release/app-release.apk`。构建后会检查 APK 不含
`assets/base/` 或 `snapshots.db`（构建器生成的 baseline profile 不属于数据
资产），并在找到 `apksigner` 时验证签名。

发布密钥必须长期有效（至少 25 年）并跨版本保持不变。不要使用 debug key
或临时测试 key；生成后把 keystore 和口令移到仓库外单独备份。证书 SHA-256
一旦用于发布就不应改变，否则已安装用户无法覆盖升级。

PKCS12 密钥库通常不支持存储密码与密钥密码不同；遇到签名失败时改用 JKS，
或重新生成 PKCS12 时把两个密码设为相同。

商店元数据位于 `fastlane/metadata/android/`，包含中英文标题、简介、完整说明
和 versionCode 对应的更新日志。这些文件只保留作历史记录，Android 冻结后不再
更新。应用图标是仓库内的矢量资源，不依赖外部图片。

## 数据

公开产物只允许包含 `distribution: public` 的参考文件；时刻表、站台、
经纬度、完整同城表和 12306 relay 时间都是 `source-required`，不得打包。
当前 release 脚本仍产出零数据 APK，也不生成或打包 `snapshots.db`。安装后
点击“配置数据源”粘贴仓库 README 中的 `source.json`，或选择包含 `state/` 和
`base/` 的完整数据包目录；“离线数据包（可选）”入口直接选 zip，不需要手写
URL 或哈希。

也可以在“设置”页粘贴返回 `source.json` 的地址，或直接粘贴完整 JSON 文本。
地址会在保存时联网校验并缓存完整配置；文本只在本地解析和保存，不会再去读取
远端 `source.json`。之后点击“从数据源更新”才会按需拉取数据。带 `lulutong`
段的增量来源会复用与桌面端相同的更新管线，在空数据目录上也能首次建立时刻表；
`package` 段的完整数据包会计算 SHA-256 后整体导入，并在本机记录首次指纹。
`source.json` 固定为 schema 1，不接受 `origins`、哈希、镜像或 `dataUrls`。
远端数据源地址只显示协议和主机，避免在界面上暴露路径中的访问令牌；内联来源
只显示能力摘要。保存前会先解析来源，显示将要使用的主机，并要求用户确认
“来源由你选择，应用不担保该来源的数据许可或正确性”。

## 在线余票

结果卡每一段都有“查余票”入口，结果页另有“只看有票”开关；两者都只在用户
显式操作时联网，切换筛选本身不会发起请求。查询复用桌面端在线层：单段一次取
余票、票价、折扣与正晚点，60 秒内存缓存、5 分钟结果缓存和 6 小时票价缓存；
失败只把该段标成“不可用”并给出重试，不影响离线搜索。在线查询默认关闭，
用户需在设置页阅读提示并显式开启；关闭时点击“查余票”或“核验当前结果”只
显示提示和“去设置”，不会发起请求。

“核验当前结果”只核验当前车站筛选后的区间，按 `(train, date, from, to)` 去重，
每轮最多 16 个唯一区间、总预算 8 秒，界面显示进度并允许取消。超时、失败或
没来得及执行的区间保持“待核验”，不会被当成无票；缓存命中不占预算。“只看
有票”只保留每一段都已核验且至少一个席别有票的方案，卡片同时区分全程有票、
部分有票、无票、未查到余票、待核验和核验失败。当前不做车内换座、账号、
候补或购票。

余票不是 `ok` 时会再查一次 12306 开行日历：只有明确返回 `stopped` 才把整条
方案从有效结果中移除，且不计入查询失败；`running` 但查不到票显示“可能未开
售”，继续保留方案；开行状态未知、网络失败或未开启联网时都不会删除方案。
开启联网核验时会对当前已有结果执行同一套开行校验，“核验当前结果”也会补做
这一步，因此关闭联网时生成的旧方案不会停留在“核验失败”状态。
在线查询日期按“搜索乘车日 + 该段跨日偏移”计算；时刻表里的 `serviceDate`
只是数据基线，不用于查询。

仅在内部冒烟时，可以把数据目录显式传给 Gradle：

```bash
gradle :app:assembleDebug -PdataDir=/tmp/android-smoke-data
```

该选项默认只把 `distribution: public` 的文件放进 APK。本机冒烟确实需要
时刻表等上游派生数据时，再显式加 `-PincludeSourceRequiredData=true`；这样
构建出的 APK 只能本机测试，不得用于公开分发。需要连运行态快照一起冒烟时
再加 `-PincludeRuntimeDb=true`，同样不得用于可分发 APK。

## 安装与验证

```bash
adb install -r packages/android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n com.yizhuan.mobile/.MainActivity
```

首次安装直接进入查询页；未配置数据时，表单上方只显示“配置数据源”紧凑入口，
不会把导入数据包当成必须先完成的步骤。导入数据后输入出发站和目的站即可查询；
乘车日期可留空。“搜索参数”卡片可调整搜索模式、中转次数、时间窗、同城站、
指定换乘站、必经站、排除车次和车型等条件。查询结果来自本地 Rust 核心。

## 排查日志

Rust 日志和 panic 统一写入 logcat，tag 为 `yizhuan`。debug APK 默认输出
Debug 级日志：

```bash
adb logcat -s yizhuan
```

release APK 默认只输出 Info；临时排查时可以提高级别，重启应用后生效：

```bash
adb shell setprop log.tag.yizhuan debug
adb logcat -s yizhuan
```

构建后核对 APK：

```bash
unzip -l packages/android/app/build/outputs/apk/debug/app-debug.apk |
  rg 'snapshots\\.db|assets/|libtrain_ffi'
```

零数据构建不应出现 `assets/base/` 或 `snapshots.db`。

## 测试

```bash
nix develop .#android --command bash -lc '
  cd packages/android &&
  gradle :app:testDebugUnitTest :app:connectedDebugAndroidTest --console=plain
'
```

JVM 测试覆盖状态 reducer、DTO 解析、实际路线推导、候选匹配与筛选计数和错误
映射；仪器测试覆盖引导态、导入错误、候选选择、结果卡片与候选/实际车站两层
筛选、200% 字号、小屏与横屏布局、旋转重建、主题与无障碍语义。
`connectedDebugAndroidTest` 会在设备上重装调试包，需要可用的 Android SDK、
真机或模拟器；测试数据不会进入 APK。

## 范围

- 覆盖离线搜索、完整数据包导入、本机数据状态，以及用户显式配置的增量或
  完整包数据源更新。
- 不接账号、遥测、自动回流或后台自动拉取；没有用户操作时不会请求网络。
- Android 客户端已冻结：不再处理新功能、兼容性适配、可复现 release 构建、
  ABI 分包、F-Droid 自建仓库或持续发布。
