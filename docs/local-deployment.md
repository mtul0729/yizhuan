# 本机部署与时刻表按需更新

站点由 Rust `yizhuan-server`（Axum）提供：静态文件从 `state/www` 读取，
搜索、时刻表解析、SQLite 快照读写、12306 核验和在线增强都在同一个服务进程里
完成。浏览器只发 `/api/*` 请求并渲染结果。

## 部署边界

这是单用户本机工具，不是面向公网的多用户服务。

- Rust 服务默认监听 `127.0.0.1:8766`；直接运行二进制或在开发机上临时验证时，
  不需要额外开放入站端口。
- 仓库的 `yizhuan-web.service` 显式设置 `TRAIN_WEB_HOST=0.0.0.0`，只用于
  可信局域网内的手机或第二台设备访问。主机防火墙必须只放行可信网段的
  `8766/tcp`，不得把该端口映射到公网。
- 账号接口只接受本机 `127.0.0.1` / `::1` 请求，局域网访问返回 `403`；12306
  会话 Cookie 只保存在本机私有状态目录。
- 当前不提供公网鉴权、多租户隔离、TLS 或面向不可信用户的限流。若需要公网
  访问，必须先设计认证、授权、传输加密和滥用防护。

本机部署由一个常驻服务和按需维护入口组成：

1. `yizhuan-web.service`：用户级 Rust 服务进程，启动前先构建 release
   二进制；静态文件读 `state/www`，时刻表与快照直接读 `state/data`；同时提供
   搜索、按需同步、在线增强和 `/api/snapshots/*` 接口。
2. `POST /api/update` 或页面上的更新按钮：按用户配置的数据源更新时刻表，只写
   本机 state；写入前备份主数据文件，失败自动回滚。公开构建不内置任何上游
   地址；未配置数据源时更新会明确失败并提示先填写数据源。首次更新可以直接
   在空数据目录上运行，`lulutong` 数据源会生成主数据文件。
3. `POST /api/snapshots/sync` 或手动 `snapshots sync`：
   按预算补未来日期的快照；需要时再手动跑 `snapshots prune`。
4. 前端发布：改 UI 后手动 `bun run build` 并 `rsync` 到 `state/www`。

仓库不安装夜间更新或预建 timer。时刻表、快照和前端都只在需要时手动更新，
避免无人值守任务在数据源异常时反复联网。

公开仓库只附带 `manual` / `public-knowledge` 来源的参考文件，不附带时刻表等
上游派生数据。首次使用时配置用户自己的 `source.json` 地址并运行
`yizhuan update --apply`，从空状态目录生成时刻表；朋友分享的完整数据包仍可用
`yizhuan data import --from <数据包>` 导入，但不是必需步骤。之后由更新接口和
服务维护，不接收 Git 仓库内的写操作。

## 数据源设置

公开构建只接受用户提供的一个 `source.json` 地址，不内置 12306 或路路通的
具体地址。设置入口：

```bash
yizhuan data source set https://example.com/source.json
yizhuan data source set --file /path/to/source.json
yizhuan data source check --file /path/to/source.json
yizhuan data source show
yizhuan data source clear
```

页面的“数据源”面板调用同一组 `GET/PUT/DELETE /api/data-source` 接口。保存前
服务会先联网读取并校验 `source.json`，失败不会覆盖旧设置。设置保存在状态根的
`数据源.json`，不在 `data/` 内；整包导入替换数据目录时不会丢失。
`--file` 只在本机 CLI 可用，适合私有部署把来源固定在本地文件；每次更新都会
重新读取该文件，页面只接受 URL。

`data source check` 在保存前逐个探测版本地址和下载镜像：版本地址读取完整
响应，数据地址只发 `Range: bytes=0-0` 获取状态和声明大小，不下载整包。输出
包含每个地址的尝试顺序、类型、HTTP 状态、耗时和字节数；单个地址失败不会
阻断其余探测，全部成功才返回零退出码。省略 `--file` 时检查已保存的数据源。

数据源文件按能力分组：

```json
{
  "schema": 2,
  "origins": {
    "kyfw": "https://example.com",
    "mobile": "https://mobile.example.com",
    "search": "https://search.example.com",
    "web": "https://www.example.com"
  },
  "lulutong": {
    "versionUrl": "https://example.com/version.json",
    "dataUrls": ["https://example.com/an.db.zip"],
    "sha256": "64 位十六进制（可选）"
  },
  "package": {
    "url": "https://example.com/data.zip",
    "sha256": "64 位十六进制",
    "mirrors": []
  }
}
```

`origins`、`lulutong`、`package` 至少存在一段。`origins` 的值只能是
scheme + host + port，不能带接口路径；接口路径由程序维护。`lulutong` 复用现有
的版本比对、增量包下载、解包和物化流程，`sha256` 可选，存在时校验下载包，
缺省时在更新日志记录实际哈希；`package` 下载整包、校验 SHA-256、解包后按
`data import --force` 导入。两者同时存在时默认走增量更新，完整包
只作为唯一来源或显式导入。所有动作都只在用户显式保存数据源或触发更新时联网，
不做后台自动拉取。URL 可以包含访问令牌，日志只打印协议与主机，不打印完整路径。
schema 1 已不再支持，保存或更新前需要按 schema 2 重新生成来源文件。

私有部署可以继续用环境变量预置来源：
`YIZHUAN_DATA_SOURCE_URL` 指向 `source.json`；
`YIZHUAN_LULUTONG_VERSION_URL` 与 `YIZHUAN_LULUTONG_DATA_URLS` 直接给出
路路通版本和增量包地址。环境变量优先于本机设置文件。

## 目录布局

Linux 默认状态目录是 `~/.local/state/yizhuan`；Windows 是
`%LOCALAPPDATA%\yizhuan`，两者结构相同。服务启动时若发现旧版
`train-transfer` 目录存在而新目录不存在，会在同一父目录内自动改名迁移；
两个目录同时存在时以 `yizhuan` 为准，旧目录原样保留。需要整体挪动时设置
`TRAIN_STATE_HOME`（状态根）或分别覆盖 `TRAIN_DATA_DIR` / `TRAIN_WWW_DIR`。

| 路径 | 内容 |
| --- | --- |
| `数据源.json` | 用户自己的 `source.json` 地址、本地文件引用或内联内容；与 `data/` 同级，整包导入替换数据目录时不会丢 |
| `data/` | 可写数据。首次部署时由 `yizhuan data import` 导入，之后只由更新接口和服务写入 |
| `data/snapshots.db` | 按服务日存放的时刻表快照、按站按日索引、逐车状态、稳定身份与刷新账本 |
| `snapshots/<时间戳>/` | 每次 `--apply` 前的数据快照，保留 10 份 |
| `www/` | 当前前端构建产物，Rust 服务的站点根目录；不承载快照数据 |

没有 release 目录和 `current` 符号链接。`www/` 是唯一线上版本，回滚靠快照和
重新构建。

## Windows 单机运行

Windows 路径不依赖 Nix、bash、systemd 或 WSL。准备：

1. 安装 [PowerShell 7](https://aka.ms/powershell)：`winget install --id Microsoft.PowerShell -e`。
2. 安装 [Bun for Windows](https://bun.sh/docs/installation)。
3. 安装 [Rust](https://rustup.rs/)，默认使用 MSVC toolchain。
4. 安装 Visual Studio Build Tools，勾选“使用 C++ 的桌面开发”，供 Rust 链接使用。

在仓库根目录双击 `scripts\windows\start.cmd`，或在 PowerShell 7 中运行：

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\windows\start.ps1
```

`start.cmd` 只负责检查并调用 `pwsh`；`start.ps1` 带
`#Requires -Version 7.0`，不会为 Windows PowerShell 5.1 做兼容。没有
PowerShell 7 时按提示安装后重试。

脚本会依次：

1. 在 `%LOCALAPPDATA%\yizhuan` 下创建 `data\`、`www\`、`cache\`，并把
   旧的 `%LOCALAPPDATA%\train-transfer` 改名迁移过来；
2. 首次运行时提示导入数据包，或从本机已有数据目录复制（跳过 `snapshots.db*`）；
3. 缺少 `node_modules` 时执行 `bun install`；
4. 用 `TRAIN_OUT_DIR` 把前端构建到 `www\`；
5. 执行 `cargo build --release -p train-service`；
6. 启动 `target\release\yizhuan-server.exe`，默认打开
   `http://127.0.0.1:8766/`。

常用参数：

```powershell
scripts\windows\start.ps1 -Lan        # 监听 0.0.0.0，供手机访问
scripts\windows\start.ps1 -Port 8780  # 换端口
scripts\windows\start.ps1 -NoBrowser  # 不自动打开浏览器
```

`-Lan` 只改变监听地址；仍需在 Windows 防火墙中把端口限制到可信局域网。脚本
不会修改防火墙规则，也不做公网端口映射。Windows 下账号会话文件放在用户目录，
继承当前用户 ACL；不像 Unix 那样额外设置 `0600`。

重新运行会复用 `data\`，不会覆盖手动修改。需要重置时先备份
`%LOCALAPPDATA%\yizhuan\data`，再删除该目录并重新运行脚本。

### Windows 安装包

面向普通用户的 `yizhuan-<版本>-x64-setup.exe` 由 GitHub Actions 的
`Windows Installer` workflow 构建，不要求本地安装编译工具。手动触发：

```bash
gh workflow run windows-installer.yml -f version=0.0.1
```

产物包含安装包、SHA-256 校验文件和安装说明。安装器使用 Inno Setup，
`PrivilegesRequired=lowest`，默认装到
`%LOCALAPPDATA%\Programs\Yizhuan`，不需要管理员权限，也不会修改 `PATH`。
程序数据仍在 `%LOCALAPPDATA%\yizhuan\data`，卸载安装包不会删除该目录。

安装包当前未做代码签名，Windows SmartScreen 会提示未知发布者；用户需点
“更多信息”→“仍要运行”。如果以后购买代码签名证书，在 CI 里给安装包签名
即可，不需要改安装脚本。

## 首次部署

项目稳定前 unit 由项目仓自带，不写进 `sysadmin` 的 NixOS 配置；系统仓只在
可信局域网接口放行 `8766/tcp`，并在 `users.users.<用户名>.linger = true` 下让
用户级 unit 随开机运行。首次安装：

```bash
mkdir -p ~/.config/systemd/user
ln -sf /path/to/yizhuan/systemd/user/yizhuan-web.service ~/.config/systemd/user/
systemctl --user daemon-reload
```

先准备依赖、生成 `www/`，再启动服务：

```bash
cd /path/to/yizhuan
nix develop . -c bun install
TRAIN_DATA_DIR=~/.local/state/yizhuan/data \
  nix develop . -c bun run build
rsync -a --delete packages/ui-web/dist/ ~/.local/state/yizhuan/www/
systemctl --user enable --now yizhuan-web.service
```

第一次启动会：

1. 发现 `data/` 为空时提示先配置数据源并运行 `yizhuan update --apply`；
2. 首次更新生成时刻表、站台和站点清单等主数据；
3. 执行 `cargo build --release -p train-service`；
4. 运行 `target/release/yizhuan-server`。

时刻表不会自动更新：需要时点页面更新按钮或调用 `POST /api/update`。没有配置
数据源时，请先填写数据源地址；也可以导入朋友分享的完整数据包。
生成物（时刻表、站台、站名列表）由更新器重建；`普速卧铺规则.txt` 和
`手动停靠站.txt` 属于用户可编辑文件，同步时不会覆盖本机版本。

改 UI 后手动构建再同步：

```bash
cd /path/to/yizhuan
TRAIN_DATA_DIR=~/.local/state/yizhuan/data \
  nix develop . -c bun run build
rsync -a --delete packages/ui-web/dist/ ~/.local/state/yizhuan/www/
```

临时验证新构建、不碰线上 `www/` 时，可以直接让 Rust 服务读 `dist/` 并换端口：

```bash
nix develop . -c cargo build --release -p train-service
TRAIN_WWW_DIR=packages/ui-web/dist \
TRAIN_DATA_DIR=~/.local/state/yizhuan/data \
TRAIN_WEB_PORT=8767 \
  target/release/yizhuan-server
```

## 按需更新与发布

项目仓的 `systemd/user/` 只提供 `yizhuan-web.service`：用户级 Rust 服务
进程，监听 `8766/tcp`，随 linger 开机启动；启动前增量构建 release 二进制。
unit 直接跑工作树里的 flake devShell。改 unit 后先
`systemctl --user daemon-reload`；项目稳定后再把服务定义搬进 `sysadmin` 的
NixOS 配置。

需要更新时刻表时，用页面更新按钮或：

```bash
curl -sS -X POST 'http://127.0.0.1:8766/api/update' \
  -H 'Content-Type: application/json' \
  -d '{"serviceDate":"2026-12-05","includeTemp":true,"addStations":true}'
```

需要预建快照时，用页面触发或：

```bash
curl -sS -X POST 'http://127.0.0.1:8766/api/snapshots/sync?date=2026-12-05&days=6&budget=2'
```

查看服务日志：

```bash
journalctl --user -u yizhuan-web.service -n 100 --no-pager
```

更新器会打印远端数据版本、图定车次、补录临客数和数据差异，这些都在服务日志
里。仓库不提供夜间 timer；数据源异常时不会无人值守地反复联网。

## 搜索与快照接口

搜索由 `crates/train-service` 在服务进程内执行：

- `POST /api/search` 接收起终点、筛选条件和乘车日；缺少该服务日快照时先按
  `[D-2, D+maxArrivalDays]` 同步窗口，成功后再搜索。
- 同一服务日第一次查询会联网补快照，通常多等数秒；之后直接读 SQLite。
  失败后退避 10 分钟，期间继续用上次成功的快照出结果并在页面提示。
- 查询发现会补全缺失的直达 / 换乘车次，并逐车向 12306 核验开行状态。
  逐车开行状态的持久化缓存尚未复用，每次搜索直接联网。
- 搜索在服务进程的 blocking 线程池执行，每次查询装载只读数据与快照库；
  单用户场景下可接受。

写接口默认开启，只接受同源浏览器请求。需要收紧时设 `TRAIN_SNAPSHOT_WRITE=0`。
`GET /api/snapshots`、`/window`、`/nearest` 与 `POST /api/snapshots/sync` 保留为
盘点和手动维护入口，页面搜索不再调用它们。

## 在线增强接口

`/api/online/train` 与 `/api/online/journey` 由同一个 Rust 服务进程提供，
不需要额外服务或环境变量。它们只做只读查询：

- 浏览器和 CLI 只请求本站接口，不直连 12306，也不接触余票 Cookie。
- 服务端集中访问 12306 站名表、余票初始化、票价和正晚点接口；批量接口最多
  8 段并逐段降级；Cookie 只保存在进程内存。
- 单次请求有 12 秒超时，结果缓存 60 秒，上游请求串行且至少间隔 500 ms。
- 上游失败、超时或 12306 改版时返回 `200` 和 `unavailable`，只影响结果卡里的在线
  区域；搜索、排序和文本输出不变。
- 正晚点只按发站查询临近车次，远日期可能返回“查询失败”；按不可用降级，不视为
  部署故障。

给机器放行出站 `443/tcp` 即可，不需要新增入站端口。验证：

```bash
curl -sS 'http://127.0.0.1:8766/api/online/train?train=G531&date=2026-12-05&from=%E5%8C%97%E4%BA%AC%E5%8D%97&to=%E4%B8%8A%E6%B5%B7%E8%99%B9%E6%A1%A5'

bun run api:check
```

日常更新不跑接口巡检：它依赖当天有车次和预售期，失败不阻塞时刻表更新。
需要巡检时手动运行，或用单独的 cron / systemd timer 调
`bun run api:check -- --json`。字段基线、状态含义和定期任务见
[api-audit.md](api-audit.md)。

## 访问与验证

本机地址：`http://127.0.0.1:8766/`。可信局域网地址：
`http://<主机局域网地址>:8766/`。

```bash
curl -sS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8766/
curl -sS http://127.0.0.1:8766/api/meta | head
ls -1 ~/.local/state/yizhuan/www | head
systemctl --user status yizhuan-web.service
```

`/api/meta` 返回数据版本、服务日、站点 / 车次数量与当前设置，可用于确认服务
读到的是哪份数据。构建产物只包含页面、样式和基础数据，不含快照数据库。

## 回滚

目录改名迁移只做同父目录 `rename`，不复制也不删除数据。需要退回旧目录时
先停止服务，再执行 `mv ~/.local/state/yizhuan ~/.local/state/train-transfer`
（Windows 对应 `%LOCALAPPDATA%` 下的同名目录）；下次启动会再次自动迁移到
`yizhuan`。若两个目录同时存在，以 `yizhuan` 为准，旧目录不会自动删除。

数据回滚（恢复快照，再手动重建发布）：

```bash
state=~/.local/state/yizhuan
ls -1 "$state/snapshots"
rm -rf "$state/data"
cp -a "$state/snapshots/<时间戳>" "$state/data"
cd /path/to/yizhuan
TRAIN_DATA_DIR="$state/data" nix develop . -c bun run build
rsync -a --delete packages/ui-web/dist/ "$state/www/"
```

整目录快照包含 `snapshots.db`；恢复数据目录时快照数据库也一起回滚。更新失败时
更新器会自动执行同样的恢复流程；
这条路径已用临时目录实测过（建快照 → 失败 → 恢复 → `sha256sum -c` 全部一致）。

应用代码回滚：切回上一个提交，重新构建 Rust release 并重启服务：

```bash
cd /path/to/yizhuan
nix develop . -c cargo build --release -p train-service
systemctl --user restart yizhuan-web.service
```

前端回滚仍按上面的手动构建和 `rsync` 发布；不要让更新接口再跑一次数据更新，
除非本来就要更新时刻表。

## 已知限制

- **只有 HTTP**：局域网访问能用全部查询功能；浏览器不缓存应用壳或时刻表。
- **无鉴权**：防火墙只对局域网放行 8766，任何能访问该端口的人都能读站点，
  也能调用写接口。写接口只做同源校验，不替代身份认证。
- **构建依赖工作区**：Web 服务启动前跑 `bun scripts/sync-seed-data.mjs` 和
  Cargo，`node_modules` 必须存在；首次部署先 `bun install`，升级依赖后也要
  重新安装。更新接口在服务进程内执行，不依赖定时任务。
- **更新失败不影响服务**：`rsync` 是最后一步，更新或构建失败时 `www/` 保持原样，
  journal 里能看到失败原因；需要时再次手动触发即可。
- **12306 核验只覆盖查询结果**：搜索时逐趟查 12306 开行日历，不在更新阶段全量
  核验一万多趟车，避免请求量过大和被限流。
- **单进程搜索**：查询在同一个服务的 blocking 线程池执行，每次装载只读数据；
  单用户或家庭局域网足够，要多用户并发需另行评估缓存与隔离。

