# 驿转 · 列车中转查询

> yizhuan — 全国铁路中转换乘查询，跑在自己电脑上的单用户工具。

## Android 客户端

[下载 `yizhuan-0.1.24-arm64-v8a.apk`](https://github.com/mtul0729/yizhuan/releases/download/android-v0.1.24/yizhuan-0.1.24-arm64-v8a.apk)
（约 23 MB，Android 7.0+，仅 arm64）。

这是 Android 客户端的一次性发布：源码保留在
[`packages/android/`](packages/android/README.md)，但应用已冻结，不再提供后续功能、
兼容性维护或持续发布；F-Droid 上架暂停。APK 不含任何时刻表或站点派生数据，安装后
可以粘贴本文“数据源”一节的 `source.json`，或使用你自己的来源；数据来源与许可由
使用者自行确认。若安装过其他签名的测试版，请先卸载再安装。版本、签名指纹和校验值见
[Android 说明](packages/android/README.md)。

## 推荐用法：agent + CLI

这个仓库自带项目级 skill，第一批用户不需要学命令，也不需要先启动 Web UI。克隆后
构建一次 CLI，在仓库根目录打开支持 `.agents/skills/` 的 agent（例如 Codex），直接
说需求即可：

```bash
git clone https://github.com/mtul0729/yizhuan.git
cd yizhuan
cargo build -p train-cli
# 把下面“数据源”一节的 JSON 保存为 source.json，然后：
./target/debug/yizhuan data source set --file ./source.json
./target/debug/yizhuan update --apply
```

然后在这个目录里对 agent 说“帮我规划下周末北京去杭州，别太折腾”。agent 会自动读取
`.agents/skills/yizhuan-travel/`，通过 `yizhuan` CLI 查站点、车次、换乘、票价和正晚点；
需要时同步日期快照。skill 覆盖全部 CLI 功能，包括直达、多换乘、拆段、快照盘点与同步、
数据校验、来源盘点和时刻表更新；写入或删除数据前会先征得同意。

skill 不需要安装，也不需要 Bun。Web UI 和 Android 客户端都是可选的图形界面；
Android 已随这次一次性 APK 冻结，日常规划与数据维护都只需要 agent + CLI。

公开仓库只包含代码、数据格式、测试，以及人工维护 / 公开知识来源的参考文件，
不附带时刻表等上游派生数据。首次使用不需要完整数据包：使用下面的 `source.json`
或你自己的数据源，`yizhuan update --apply` 会从空数据目录初始化。朋友分享的
完整数据包仍然可以通过 `data import` 导入，但它只是可选的离线加速方式。

## 数据源

下面这份 `source.json` 可以直接保存成文件，或粘贴到 Web UI / Android 的
“配置数据源”：

```json
{
  "schema": 1,
  "lulutong": {
    "versionUrl": "http://down.lltskb.com/android.ver"
  }
}
```

```bash
# 保存为仓库根目录的 source.json 后
./target/debug/yizhuan data source set --file ./source.json
./target/debug/yizhuan update --apply
```

它只负责定位路路通的版本文件，不含 12306 账号、Cookie 或查询接口。数据由第三方
提供，来源、许可和使用范围由使用者自行确认；项目不担保数据正确性或持续可用。
版本入口是明文 HTTP，更新流程会做包体上限、结构校验和原子替换，但无法独立验证
发布方。若权利人提出要求，会移除这个地址。

### 可选的 Web UI

如果确实需要浏览器界面，Web UI 仍可选择部署；它和 CLI 共用同一个 Rust 服务。
把列车中转查询的思路落到 Rust 核心与本机 Axum 服务；Rust 服务是唯一后端。
这个项目最初源于群友的讨论与灵感，在此致敬群友。浏览器只提交查询参数并渲染
结果，不承担时刻表解析、搜索、快照同步或 12306 核验。

部署形态是单用户本机工具：服务默认只监听 `127.0.0.1`；需要手机或其他可信
设备访问时，显式设置 `TRAIN_WEB_HOST=0.0.0.0`，并由主机防火墙限制在可信
局域网。它不是公网多用户服务，不提供租户隔离、公网鉴权或 TLS。

默认部署是本机站点（`http://127.0.0.1:8766/`），由
`crates/train-service` 的 `yizhuan-server` 提供静态文件和 `/api/*`。
详见 [docs/local-deployment.md](docs/local-deployment.md)。

## 项目阶段

项目仍在早期阶段，CLI 参数、HTTP API、JSON 输出、数据格式和数据库 schema
都可能随版本调整，当前不承诺向后兼容。依赖这些接口的脚本应固定到具体提交或
Release；升级前请备份运行数据。文档中明确写出的稳定契约会尽量保持，但早期
阶段仍可能变更，并会在提交或发布说明中注明。

## 获取代码

GitHub 是主仓库，Gitee 是国内只读镜像：

| 站点 | 地址 | 用途 |
| --- | --- | --- |
| GitHub | [github.com/mtul0729/yizhuan](https://github.com/mtul0729/yizhuan) | 主仓库、Issue、Pull Request |
| Gitee | [gitee.com/f57ggh458d/yizhuan](https://gitee.com/f57ggh458d/yizhuan) | 国内只读镜像，同步可能延迟几分钟 |

```bash
git clone https://github.com/mtul0729/yizhuan.git
# 国内网络较慢时
git clone https://gitee.com/f57ggh458d/yizhuan.git
```

Gitee 镜像在 `main` 更新后自动强推，只同步代码分支和标签，不同步 Issue、
Pull Request、Wiki 或 Release。问题与合并请求请优先提交到 GitHub。

## 可选：Windows 图形界面

如果更想用浏览器界面、不想安装 Bun、Rust 和编译工具，可以直接到
[GitHub Releases](https://github.com/mtul0729/yizhuan/releases) 下载
`yizhuan-0.0.1-x64-setup.exe`。安装包按当前用户安装，不需要管理员权限；
安装包没有代码签名，SmartScreen 提示“未知发布者”时点“更多信息”→“仍要运行”。
安装完成后会启动驿转并打开 `http://127.0.0.1:8766/`。安装包不含时刻表数据，
首次使用在页面“数据源”面板填写自己的 `source.json` 地址，然后点“一键更新”即可
从空目录初始化；也仍然可以导入朋友分享的完整数据包。

想从源码运行，或需要使用 `-Lan`、自定义端口等参数：

面向不熟悉命令行的 Windows 用户：先安装 [PowerShell 7](https://aka.ms/powershell)
（`winget install --id Microsoft.PowerShell -e`）、[Bun](https://bun.sh/docs/installation)、
[Rust](https://rustup.rs/) 和 Visual Studio Build Tools（勾选“使用 C++ 的桌面开发”），
然后双击 `scripts\windows\start.cmd`，或在 PowerShell 7 中运行：

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\windows\start.ps1
```

入口脚本会检查 `pwsh`；没有 PowerShell 7 时会提示安装，不会回退到
Windows PowerShell 5.1。

首次运行会自动安装依赖、构建前端与 Rust 服务，并打开
`http://127.0.0.1:8766/`。数据、站点和缓存放在
`%LOCALAPPDATA%\yizhuan`（`data\`、`www\`、`cache\`）；再次运行会复用
`data\`，不覆盖手动修改。旧版本的 `%LOCALAPPDATA%\train-transfer` 会在
首次启动时自动改名迁移到新目录。要重置就先备份再删除该目录。手机访问用
`scripts\windows\start.ps1 -Lan`，并只在 Windows 防火墙中放行可信局域网。

## 功能

- **中转查询**：普速 / 高铁混合，最多 3 次换乘；支持出发/到达时间、车次类型、
  禁用车次、指定换乘站等筛选。
- **多换乘与拆段**：多换乘束搜索、拆段方案、同城车站换乘、紧凑换乘。
- **站台信息**：结果中标注乘车站台；站台文件按需加载，不阻塞首屏。
- **数据维护**：手动补站、普速卧铺规则、导入数据文件、重新载入；全部写入
  服务端数据目录。
- **按需快照**：缺少乘车日时刻表时由服务端同步该日期窗口并写回 SQLite，
  下一次查询直接命中本地数据。
- **增量同步**：同步窗口只补缺失或已过期的服务日，未过期日期不重复联网；
  重新抓取时按内容哈希判等，正文未变不升 `revision`，变了才升。
- **按查询补全**：首次查某个站对时，用 12306 车站大屏找快照里缺失的车次，
  逐趟拉停站写入按车次覆盖；不重抓整天，结果缓存 10 分钟。
- **补全观测**：按服务日、站对与来源聚合补全写入、未变、跳过原因、失败与换乘重查
  效果，用 `snapshots discovery-stats` 查看；观测不影响搜索。
- **12306 核验 / 临客补录**：服务端按结果车次查询开行日历，状态写入
  `snapshots.db`，同一服务日在 TTL 内不重复联网。
- **在线增强（只读）**：结果页可按车次或整条行程手动查 12306 余票、成人票价、
  折扣与积分兑换标志，并按发站查正晚点；请求只走本项目服务端，结果与票价写入
  SQLite 短缓存，失败时局部降级，不参与搜索与排序。
- **本机只读账号**：页头扫码登录 12306，会话写入本机私有文件
  （`0600`），服务重启可恢复；可手动读取本人未出行订单，提示停运、晚点与
  同订单联程换乘余量不足。提醒仅供参考，不构成出行保障；不读取乘车人、
  候补或积分，也不做购票。登录不用于公共时刻表 / 余票抓取，也不提高查询额度。
  Unix 下会话文件权限为 `0600`；Windows 下放在当前用户目录，继承用户 ACL。

公开仓库只附带人工维护和公开知识整理的数据文件：`假同城车站.txt`、
`普速卧铺规则.txt`、`手动停靠站.txt`、`同城车站-公开知识.txt`、
`车站补充.txt`、`车站排除.txt`。
`数据清单.json` 由本地更新或 `data-check` 生成，不进入仓库。时刻表、站台、
经纬度、完整同城表和 12306 relay 时间属于 `source-required`，不随公开
仓库或公开构建分发。导入后的可写数据在
`~/.local/state/yizhuan/data`（Windows 为 `%LOCALAPPDATA%\yizhuan\data`）。
代码和 APK 不内置任何上游时刻表数据地址。首次使用时可以保存上面的
`source.json`，或填写自己的数据源地址，从空数据目录初始化；朋友分享的完整
数据包是可选的离线导入方式：

```bash
yizhuan data source set --file ./source.json
yizhuan data source set https://example.com/source.json
yizhuan update --apply
```

数据源地址返回 schema 1 的 `source.json`，只用 `lulutong` 或 `package`
描述数据在哪里；两段至少存在一段，可以同时存在：

```json
{
  "schema": 1,
  "lulutong": {
    "versionUrl": "https://example.com/android.ver"
  }
}
```

```json
{
  "schema": 1,
  "package": {
    "url": "https://example.com/data.zip"
  }
}
```

`source.json` 不写 12306 入口、哈希、镜像或 `dataUrls`。设置保存在
`~/.local/state/yizhuan/数据源.json`，删除或替换 `data/` 不会丢。配置后，页面
按钮或 `yizhuan update --apply` 会按需拉取；没有配置时只提示配置数据源，不会
静默联网。`lulutong` 段会从版本文件取得当前增量包并生成时刻表、站台、双编号
和经纬度等主数据；`package` 段则导入完整数据包，两者都能从空目录开始。两份都
存在时默认走增量更新。

12306 在线余票查询不属于数据源：默认关闭，在设置页阅读提示后显式开启。
公开代码内置 12306 默认入口，私有部署可用 `YIZHUAN_12306_KYFW_ORIGIN`、
`YIZHUAN_12306_MOBILE_ORIGIN`、`YIZHUAN_12306_SEARCH_ORIGIN` 和
`YIZHUAN_12306_WEB_ORIGIN` 覆盖。数据源本身仍可用
`YIZHUAN_DATA_SOURCE_URL` 或 `YIZHUAN_LULUTONG_VERSION_URL` 预置。

## 结构

- `packages/core/`：TypeScript 共享类型、数据清单与被 UI / 测试复用的纯函数；
  搜索与时刻表主链在 Rust。
- `crates/train-core/`：Rust 领域核心，搜索、快照窗口与在线数据解析。
- `crates/train-host/`：平台适配：本地数据、SQLite 快照、12306 与路路通。
- `crates/train-service/`：Axum HTTP 服务与静态站点，生产入口。
- `crates/train-cli/`：Rust CLI。
- `packages/data-manifest/`：数据清单实现，负责 SHA-256、原子写入和一致性校验。
- `packages/ui-web/`：HTML + 原生 DOM + 一个 CSS 的 Web UI；没有 React / Vite /
  Tailwind。
- `packages/ui-web/web/`：页面入口、视图、对话和状态；只通过 `web/api/client.ts`
  访问 `/api/*`。
- `packages/ui-web/scripts/build.ts`：Bun.build 生产构建，产出 `dist/`。
- `.agents/skills/yizhuan-travel/`：面向 agent 的出行规划与数据运维 skill，
  覆盖全部 CLI 命令；在仓库根目录启动 Codex 即自动发现。
- `data/base/`：数据目录占位与格式说明；公开仓库不分发真实时刻表。配置数据源后
  用 `yizhuan update --apply` 从空目录初始化，数据落到本机 state 目录；也可以
  用 `yizhuan data import --from <数据包>` 导入朋友分享的数据包。普通实例导出的
  候选批次只用于维护者人工 diff / 合并，不自动回流。

核心数据加载顺序：补充站 → 时刻表 → 经纬度 / 站台属性 → 排除 → 双编号分组 →
同城关系。浏览器首屏只下载页面壳和基础数据，搜索与快照读取都在服务端完成。

## 文档

每份文档只拥有自己那一类事实，不重复别人的内容：

| 文档 | 写什么 | 什么时候改 |
| --- | --- | --- |
| [data-format.md](docs/data-format.md) | 数据文件格式与校验 | 改数据契约 |
| [local-deployment.md](docs/local-deployment.md) | 本机部署与时刻表按需更新 | 改部署方式 |
| [api-audit.md](docs/api-audit.md) | 上游接口巡检、字段基线与定期任务 | 改接口或巡检策略 |
| [performance-bench.md](docs/performance-bench.md) | 核心搜索离线基准的用法与边界 | 改基准或性能结论 |

## 常用命令

开发环境由 `flake.nix` 提供（Bun + Chromium + rsync + unzip）：

```bash
nix develop .          # 进入 devShell，首次先 bun install
```

Windows 不依赖 Nix：先用 `scripts\windows\start.cmd` 跑起来；单独验证时安装
Bun、Rust 和 VS Build Tools，再运行 `bun run typecheck`、`bun test`、
`cargo build --release -p train-service`。`bun run check` 依赖 bash / Nix，
Windows 上不要用。

```bash
bun install               # 首次安装依赖
bun run dev               # 本地开发（Rust 服务 + 热构建），http://127.0.0.1:5173
bun run build             # Bun.build 生产构建，输出 packages/ui-web/dist
bun run serve             # 启动 Rust 本机服务（需在 nix develop 内）
bun run typecheck         # 核心、数据清单和 Web 的类型检查
bun test                  # 核心、数据清单与 Web 单测
bun run data:check        # 校验仓库种子数据与数据清单
bun run data:check:runtime  # 校验本机运行时数据（~/.local/state/yizhuan/data）
bun run api:check         # 显式联网巡检 12306 与路路通接口
bun run smoke:web         # 浏览器冒烟：加载 → 示例查询
bun run smoke:mobile      # 390×844 手机视口冒烟
bun run accept:web        # 隔离数据 + 自起服务的浏览器验收（含城市出发）
bun run verify:slice      # 临时 worktree 校验暂存改动（复用 target/ 与 node_modules）
nix develop --command cargo run --release -p train-bench -- --help  # 核心搜索基准
nix develop .#android     # 仅在复现最后一次 Android 构建时使用（已冻结）
```

冒烟脚本用 `CHROME_PATH` 指定的 Chromium，devShell 已设置好；也可以用同一个
`APP_URL` 指向正在运行的服务。
`accept:web` 使用 `data/base` 下的本地数据副本（需要本机已有数据）、放入
12306 站名 fixture 并自行启动服务，不读写正式数据、设置或缓存；截图和通过项落在
`/tmp/yizhuan-acceptance/<时间>/`（Windows 在 `%TEMP%` 下）。验证已运行的服务时传
`--url http://127.0.0.1:5173/`。

## 命令行

CLI 是纯 Rust 二进制 `yizhuan`，不经过 Web 服务，也不经过 Bun。构建并加入
`PATH` 后即可直接调用：

```bash
cargo build -p train-cli
export PATH="$PWD/target/debug:$PATH"
```

```bash
yizhuan info

yizhuan search 北京 上海 \
  --depart 07:00 --arrive-before 22:00

yizhuan search 北京南 杭州东 --mode multi --json
yizhuan search 北京 上海 --date 2026-12-01
yizhuan search 北京 上海 --date 2026-12-01 --no-verify
yizhuan search 北京 上海 --date 2026-12-05 --sync
yizhuan search 深圳 乌鲁木齐 --dates 2026-12-07,2026-12-08,2026-12-09

yizhuan stations 北京 --limit 20
yizhuan stops G1
yizhuan snapshots list
yizhuan snapshots sync --date 2026-12-05 --days 4 --budget 4
yizhuan snapshots sync --date 2026-12-05 --force --budget 4
yizhuan snapshots status --date 2026-12-07 --station 北京南 --budget 24
yizhuan snapshots station 深圳 --from 2026-12-07 --to 2026-12-09
yizhuan snapshots discovery-stats --from 2026-12-01 --to 2026-12-31
yizhuan snapshots train G1 --date 2026-12-07
yizhuan snapshots sync --date 2026-12-05 --days 6 --budget 2
yizhuan snapshots prune --keep-past 3
yizhuan provenance --kind manual-stop --all
yizhuan data-check --data-dir data/base

yizhuan online G531 --date 2026-12-05 \
  --from 北京南 --to 上海虹桥

yizhuan api check --json
yizhuan api check --date 2026-12-12 --train G531 --json

bun run build:cli   # 构建发布版：target/release/yizhuan
```

`search` 默认联网核验 12306 停运车次；不可用或离线场景用 `--no-verify` 跳过核验。
查询时还会按站对查 12306 车站大屏补全缺失车次（`--no-discover` 关闭，
`--discover-budget N` 控制单次补几趟）；结果仍缺车时会提示再查一次可继续补全。
`--json` 输出稳定的纯数据结构，脚本里用 `jq` 处理。`stations`、`info`、`stops`
也支持 `--json`。退出码：成功 `0`，运行错误 `1`，用法错误 `2`。

不同出发日期的时刻表可能不同。`--date` 选择对应服务日的快照；默认只读本地
SQLite（`<数据目录>/snapshots.db`），缺数据时回退单份 `列车时刻表.txt` 并提示。
`--sync` 会在查询前按 `[D-2, D+maxArrivalDays]` 窗口做有限刷新，`--sync-budget N`
控制本次最多刷新几个服务日；`snapshots list` 只盘点、不联网，`snapshots sync`
可单独维护。怀疑本地快照过旧时，用 `snapshots sync --force` 忽略 TTL 和失败退避
重抓整窗；它仍受 `--budget` 限制，也不会抢占正在执行的任务。整日时刻表来自路路通，
12306 继续负责单趟停站、开行状态和在线余票 / 票价增强。

Web 查询同样会在缺少乘车日快照时先按需补全再出结果。补全失败时回退到已有快照并
在页面明确提示。`TRAIN_SNAPSHOT_WRITE=0` 可关闭 Web 写接口。
`--dates` 用逗号分隔一次比较多个乘车日，最多 31 天；文本结果按日期分段，
JSON 放在 `dates[]` 中逐日返回，每段车次带实际 `serviceDate`。
多换乘模式默认只等 4 小时、总时长 24 小时；要接次日车次时加 `--overnight`，
把单次等待放宽到 12 小时、总时长放宽到 48 小时。

需要预建未来快照时，手动运行
`snapshots sync --date <起始日> --days 6 --budget 2`：窗口另含回看 2 天，单次
最多刷新 2 个服务日；仓库不安装夜间 timer，需要时手动执行。单日失败只写账本，
不影响查询。清理时用 `snapshots prune`，默认删除 3 天前的过去快照与账本行，
未来日期全部保留（远期快照可能很久才用一次），并且无论如何至少保留最新 1 份；
`snapshots prune` 可手动执行，用 `--keep-future N` 才会额外限制未来范围，
`--keep-min N` 调整最少保留份数。
`snapshots station` 读取按站按日发车索引，用于一次查看某站在多天里的发车；
缺少索引的快照在第一次查询时自动补建，清理快照时索引一起删除。
`snapshots status` 主动核验某站某日发车的 12306 开行状态，结果写入逐车状态表；
默认只核验过期项，`--force` 忽略缓存重核，`--budget 0` 只盘点不联网。它只覆盖
该站发车车次，不替代路路通的整日时刻表。
`snapshots discovery-stats` 读取补全观测表，按日期、站对与来源汇总写入率、
未变 / 跳过原因 / 失败、预算限制，以及换乘段重查前后的方案数；它只读本地
SQLite，缺少原始原因的记录显示为未归因。

`provenance` 盘点同城接驳、手动补站、站台与经纬度文件的来源、优先级、核验时间
和数据版本。记录写入 `snapshots.db` 的 `derived_provenance` 表；内容未变时不
重复刷新，可用于回答某个接驳时间或补站值是谁、何时写入的。

`data-check` 只读校验时刻表、经纬度、站台和 `数据清单.json`；
`--write-manifest` 生成清单，`--strict` 让清单缺失或解析告警也返回非零。

`online` 由 CLI 直连 12306，需要网络；上游失败时返回不可用，不影响离线搜索。
余票可用时列出席别、成人票价与折扣，并标出支持积分兑换的车次（不查询积分余额）。
正晚点按发站查询当前预计时刻；官方只承诺覆盖临近 3 小时，远日期可能返回“查询
失败”，此时按不可用降级。

`api check` 联网巡检站名表、余票初始化与查询、票价、正晚点、车站大屏、开行状态、
停站、车次身份和路路通版本文件。它把真实响应整理成“字段路径 + 类型”与仓库基线
比较，只报告缺失、改型、新增字段和解析失败，不输出响应正文、Cookie 或账号数据。
账号接口默认跳过；加 `--include-account` 也只检查二维码创建，不轮询登录。
完整说明见 [docs/api-audit.md](docs/api-audit.md)。

加 `--seat-change` 会查同一列车的分段购票（车内换座）：CLI 按停站枚举切分点，
逐段查余票，两段都有票才返回，并给出换座站与分段价格。

时刻表更新也走同一个入口，默认 dry-run：

```bash
yizhuan update          # 下载、解析并报告差异，不写数据
yizhuan update --apply  # 写入；自动快照，校验失败回滚
```

数据目录按以下顺序选择，第一个可用的生效：

1. `--data-dir <目录>`
2. 环境变量 `TRAIN_DATA_DIR`
3. 本机部署数据 `~/.local/state/yizhuan/data`（Windows 为
   `%LOCALAPPDATA%\yizhuan\data`）

完整的 `search` 筛选、模式和输出选项见 `yizhuan search --help`。

## Agent skill（skills + CLI）

`.agents/skills/yizhuan-travel/` 是面向 agent 的出行规划 skill：agent 负责追问、
站点消歧、拆段和取舍，CLI 负责提供时刻表、换乘和票价事实。适合从一个模糊的出行
想法开始，例如“下周末去杭州，别太折腾”或“成都去敦煌，路上住一晚也行”。

它不只覆盖 `search`：`direct`（只查直达）、`multi`（多换乘束搜索）、`split`
（拆段替换）、`stations` / `stops`、`online`（余票 / 票价 / 正晚点 / 车内换座）、
`info` / `stats`、`snapshots` 全部子命令、`update`、`data source`、`data-check`
和 `provenance` 都在 skill 里有对应的使用场景。命令输出和错误码契约见
[docs/cli.md](docs/cli.md)。

Codex 会从当前目录向上扫描 `.agents/skills/`，所以在仓库根目录打开 agent 即可自动
发现，不需要安装：

```bash
git clone https://github.com/mtul0729/yizhuan.git
cd yizhuan
cargo build -p train-cli
```

然后在仓库根目录启动 Codex，直接说需求，例如“帮我规划下周末北京去杭州，别太折腾”。
其他支持项目级 `.agents/skills/` 的客户端同理；只支持个人 skill 目录的客户端，
把 `.agents/skills/yizhuan-travel` 链接到它自己的 skills 目录。

skill 优先调用当前仓库构建出的 `target/debug/yizhuan`，避免误用系统里的旧版本；
找不到时才回退到 `PATH` 里的 `yizhuan`。它不会另起一套搜索逻辑，所有时刻表事实
仍由本仓库 CLI 给出。构建需要 Rust 工具链，不需要安装 Bun 也能查询。遇到写入或
删除数据的命令（例如 `update --apply`、`snapshots prune`），skill 会先说明影响并
征得同意。

Web UI 和 Android 不是 skill 的运行前提，也不需要为了使用 skill 而启动或安装；
agent 只通过 CLI 完成查询、核验和数据维护。

## 搜索算法

普通模式是分层标签搜索，多换乘是束搜索，拆段是对高铁段的后处理替换。
结果为空时还会按“两端直达车程”给出中转枢纽推荐；在线余票、票价与正晚点单独立项，
不进入核心搜索。

## 数据格式

基础数据文件继续用 `.txt`，但按用途和来源分开：时刻表、站台、经纬度等大文件
是自动生成的 Tab 分隔表格，禁止手改；`手动停靠站.txt`、`普速卧铺规则.txt`、
`假同城车站.txt` 是人工覆盖文件，更新时保留；`同城车站-公开知识.txt` 是
人工整理的常见站对子集，可随公开仓库发布；`同城车站.txt` 与 12306 派生的
`同城换乘时间.txt` 属于用户数据源，本地完整表优先、公开知识子集补缺、官方值
兜底。格式契约与列定义见 [docs/data-format.md](docs/data-format.md)。

按服务日变化的时刻表快照按需写入 `<数据目录>/snapshots.db`（数据目录是仓库
种子时写本机 state），不生成按日 `.txt` 或索引文件，查询时只读取当前窗口。
构建不导出快照 JSON，浏览器也不直接读取快照文件。
12306 的逐车开行状态也写入同一个数据库的 `train_service_status` 表，按
`车次 + 服务日` 保存 `running / stopped / unknown`、核验时间、来源与快照版本。
确定状态默认 10 分钟 TTL；核验失败作为 2 分钟负缓存，避免反复打上游。
Web 搜索与 CLI 共用这份状态。
同城接驳、手动补站、站台与经纬度文件的来源审计存在 `derived_provenance` 表，
只记录来源元组，不复制时刻表正文。
稳定身份存在 `train_identity` / `station_identity`，并同步写进快照正文：车次行前
的 `@train_no` 记录 12306 内部号，停靠站第 4 列记录电报码。用
`snapshots identity --date YYYY-MM-DD` 按需补齐，不做全国枚举。

每次成功更新会生成 `数据清单.json`，绑定 4 个生成文件的数据版本、大小、
SHA-256、来源和分发边界；发布前用 `yizhuan data-check --strict` 检查。
非生成文件的来源也登记在数据文件注册表中，公开仓库只跟踪 `public` 项，
`source-required` 项由用户导入或通过 `source.json` 获取。Web 构建也会校验
已有清单，缺失时按当前数据生成到 `dist/data/`。

## 时刻表维护

```bash
# 默认 dry-run：下载并解析，只报告差异，不写数据目录
yizhuan update

# 真正写入本机 state；自动建快照，校验失败回滚
yizhuan update --apply

# 只有确实要刷新某个显式数据目录时才指定
yizhuan update --apply --data-dir <数据目录>

# 不补录 12306 临客，快很多
yizhuan update --no-temp
```

## 可选：Web UI 部署

本机部署只有一个 Rust 服务进程，同时提供静态文件和 `/api/*`；
`yizhuan-web.service` 启动前会先 `cargo build --release -p train-service`。
仓库不安装夜间更新或预建 timer：时刻表更新走页面按钮或 `POST /api/update`，
快照预建走 `POST /api/snapshots/sync` 或手动 CLI；前端改动后手动构建并同步到
state 的 `www/`。systemd unit 随仓库提供，端口由主机防火墙放行。

下面以 Linux systemd 为例；Windows 直接双击 `scripts\windows\start.cmd`，
不需要 systemd、Nix 或 rsync。

首次安装和启用：

```bash
cd /path/to/yizhuan
mkdir -p ~/.config/systemd/user
ln -sf "$PWD/systemd/user/yizhuan-web.service" ~/.config/systemd/user/
systemctl --user daemon-reload

nix develop . -c bun install
TRAIN_DATA_DIR=~/.local/state/yizhuan/data \
  nix develop . -c bun run build
rsync -a --delete packages/ui-web/dist/ ~/.local/state/yizhuan/www/
systemctl --user enable --now yizhuan-web.service
```

之后按需更新时刻表：

```bash
curl -sS -X POST 'http://127.0.0.1:8766/api/update' \
  -H 'Content-Type: application/json' \
  -d '{"serviceDate":"2026-12-05","includeTemp":true,"addStations":true}'
```

目录、按需更新、回滚和限制见 [docs/local-deployment.md](docs/local-deployment.md)。

## 部署边界

Linux 端面向单用户本机或可信局域网，不面向公网多用户访问。

- 直接运行 `yizhuan-server` 时默认只监听 `127.0.0.1:8766`。
- 仓库提供的 systemd unit 显式设置 `TRAIN_WEB_HOST=0.0.0.0`，供手机等可信
  设备在局域网内访问；必须由主机防火墙把 `8766/tcp` 限制在可信网段，不能做
  公网端口映射。
- 12306 账号接口只接受本机 `127.0.0.1` / `::1` 请求；会话 Cookie 不应离开
  本机状态目录。
- 当前没有公网鉴权、多租户隔离、TLS 或面向不可信用户的限流。若未来需要公网
  访问，应重新设计安全边界，而不是直接暴露本机服务。

当前产品依赖本机常驻服务：搜索、按需快照同步、12306 核验和在线增强都在服务端
完成。

## 许可证

本项目代码采用 [GNU Affero General Public License v3.0 only](LICENSE)
（`AGPL-3.0-only`）。

- 可以修改、再分发，也可以商业使用。
- 分发修改版，或通过网络向用户提供修改版服务时，必须按 AGPL-3.0 提供对应源码。
- 公开仓库不包含真实时刻表数据。你导入或分享的数据不在本项目代码许可证的
  授权范围内；来源、使用范围和再分发条款由数据提供方与使用者自行确认。详见
  [NOTICE](NOTICE)。

更完整的中文说明见 [docs/license-zh.md](docs/license-zh.md)。该文件是非官方
说明，不改变许可证文本；法律效力以 [LICENSE](LICENSE) 英文原文为准。
