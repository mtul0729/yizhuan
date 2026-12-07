---
name: yizhuan-travel
description: 用驿转（yizhuan）CLI 把模糊的中国铁路出行想法收敛成可执行方案。用户说“下周末想去杭州”“从北京去上海，别太折腾”“成都去敦煌，路上住一晚也行”“顺便去苏州”“帮我看看怎么中转”时使用；也用于查站点、车次、换乘可行性、票价与正晚点，以及快照同步、数据校验和时刻表更新。时刻表事实只来自本机 yizhuan CLI。
---

# 驿转出行规划

把模糊意图变成 2–4 个可比较的铁路方案。CLI 是事实来源，你负责追问、拆段和取舍。
本 skill 随公开仓库分发，位于 `.agents/skills/yizhuan-travel/`；在仓库根目录启动
Codex 会自动发现，不需要另外安装。

用户不需要先学命令，也不需要启动 Web 服务。把仓库克隆到本机、构建一次 CLI，在仓库
根目录打开 agent，直接说“下周末去杭州，别太折腾”即可。你负责把需求翻译成下面的
命令，并在写入数据前征得同意。公开仓库不附带真实时刻表数据，但首次使用不需要
人工整理的完整数据包：仓库根目录 README 的“数据源”一节有一份可直接保存的
`source.json`；使用它或用户自己的来源后，`lulutong` 数据源可以从空数据目录生成
时刻表。没有数据时先处理数据，再开始规划。

Web UI 和 Android 客户端是可选且已冻结的界面；不要要求用户先启动 Web 服务或安装
APK，所有查询、核验和数据维护都通过 CLI 完成。

## 找到 CLI

优先用当前仓库里的 CLI，避免误用系统里的旧版本。按顺序试，取第一个可用的入口：

1. 若当前在 yizhuan 仓库根目录（存在 `crates/train-cli/Cargo.toml`）：首次先
   `cargo build -p train-cli`，再运行 `target/debug/yizhuan --version`
2. `yizhuan --version`

仓库 CLI 是纯 Rust 二进制，只需要 Rust 工具链，不需要 Bun。数据只用用户提供、
确认或仓库 README 给出的数据源 URL；不要自行编造下载地址。
下文用 `yizhuan` 代指实际入口。凡是要引用给用户的时刻、车次、票价，都用
`--json` 调用。都找不到时先问用户仓库或数据目录的位置。

先看数据状态：

```bash
yizhuan info --json
yizhuan snapshots list --json
```

如果报“找不到时刻表数据”，不要继续猜车次，也不要自行编造数据地址。先运行
`yizhuan data source show --json`：

- 已配置数据源：确认用户同意联网后运行 `yizhuan update --apply`，再重新检查。
- 未配置数据源：请用户给出一个返回 `source.json` 的 URL，确认后运行
  `yizhuan data source set <url>`，再运行 `yizhuan update --apply`。
- 用户有朋友分享的完整数据包：仍可执行 `yizhuan data import --from <数据包目录>`；
  这只是可选路径，不是首次使用的必要条件。

数据来源和使用范围由用户自行确认，不要替用户判断是否“完全合法”。没有数据源时，
不要从非官方渠道下载数据。

`info` 给出数据版本和开行日期；`snapshots list` 给出已缓存的乘车日。`info` 不保证
目标日已有快照，实际使用日期以搜索结果的 `dataAsOf` 为准。目标日期不在覆盖范围
内时，先说明“需要联网补快照”，再决定是否加 `--sync`。

只想核验某站某日发车的开行状态时，用
`yizhuan snapshots status --date ... --station <站名> --json`；默认只核验过期项，
`--force` 重核，`--budget 0` 只盘点。它不补整日时刻表，整日方案仍用 `search`。

## 命令地图

全部功能在同一个 `yizhuan` 二进制里。参数记不清时先运行
`yizhuan <命令> --help`，不要猜。所有查询和盘点命令都支持 `--json`；
`snapshots render` 输出时刻表正文，是例外。

| 用户想做什么 | 命令 |
| --- | --- |
| 默认的中转换乘规划 | `search <出发站> <目的站> [选项]` |
| 无解时找共同中转枢纽 | `hubs --from ... --to ...` |
| 明确不要换乘 | `direct --from ... --to ...` |
| 愿意多换乘，或普通搜索组合不够 | `multi --from ... --to ...` |
| 把高铁 / 动车段拆成多段比较 | `split --from ... --to ...` |
| 查车站、做城市消歧 | `stations <关键字>` |
| 查某车次停站 | `stops <车次>` |
| 余票、票价、正晚点、车内换座 | `online <车次> --date ... --from ... --to ...` |
| 看数据版本与规模 | `info`、`stats` |
| 盘点或刷新日期快照 | `snapshots list`、`snapshots plan`、`snapshots sync` |
| 查某站在日期区间内的发车 | `snapshots station <站名> --from ... --to ...` |
| 核验某站某日开行状态 | `snapshots status --date ... --station ...` |
| 更新时刻表 | `update`（默认 dry-run） |
| 配置或探测数据源 | `data source show`、`data source set`、`data source check` |
| 导出 / 导入完整数据包 | `data export --with-base`、`data import` |
| 审核 / 合并候选数据（维护者） | `data diff`、`data merge` |
| 校验数据、查来源 | `data-check`、`provenance` |

`search` 本身也接受 `--mode multi` 和 `--mode split`，搜索算法与独立命令等价；独立
命令参数更少，只做一种模式时更直接。两者的 JSON 字段命名不同，见下面的“读数”说明。

## 对齐出行意图

先填这些槽位，再从原话推断；缺的才问：

- 出发地、目的地：城市还是具体车站
- 日期或日期范围；去程与返程
- 出发、到达时间窗
- 换乘容忍：最多几次、能否同城换站、能否隔夜
- 预算、同行人、行李、席位偏好
- 是否多目的地，例如“顺便去苏州”

一次最多问两个会改变方案的问题，并给出默认值。相对日期先按今天换算成绝对日期，
复述一次再查。“下周末”在当前是周五时要明确到周六、周日两个日期，不要直接猜。

把偏好直接变成参数：

- 只坐高铁 / 动车：`--types G,D,C`
- 只坐普速、不走高铁动车：`--types T,K,Z,N,V,Y`（车型字母以数据源为准）
- 老人、小孩或不想折腾：`--max-transfers 0` 或 `1`
- 可以隔夜换乘：`--overnight`
- 必须经过某地：`--must-pass 站名`
- 指定换乘站：`--transfer-station 站名`
- 到达必须当天 / 次日：`--same-day` / `--next-day`
- 排除全卧铺 / 全软卧：`--exclude-no-hard-seat` / `--exclude-soft-sleeper`

## 站点消歧

城市名不是车站名。先查：

```bash
yizhuan stations 北京 --json --limit 50
```

- 用户说城市：说明会覆盖同城主要站，然后从 `stations` 结果里先查前 3–5 个
  （通常主要站排在前面，读 `stations[].name`），不必等用户逐个确认。
- 用户说具体站：只查该站。
- 站名带“站”后缀时 CLI 会尝试去掉；仍找不到就换关键字，不要硬猜。

## 查询

先跑离线初筛，快且稳定：

```bash
yizhuan search 北京南 上海虹桥 \
  --date 2026-12-12 --depart 17:00 --arrive-before 23:30 \
  --max-transfers 1 --top 20 --no-verify --json
```

城市多站时，对每个主要站分别查询，再按 `plans[]` 合并；优先直达、同站换乘、
总时长短的方案。日期灵活时用 `--dates D1,D2,...`，一次最多 31 天。
多日期结果的方案在 `dates[]` 里，每项有自己的 `travelDate`、`plans`、
`staleNotice`；不要只看顶层 `count`。

`--same-city` 只扩展**出发城市**：可能先插一段 `cityLegs` 市内接驳，再从同城另一站
上车；它不扩展目的站，也不增加 `transfers`。`cityLegs` 的 `start` / `end` 可能不是
实际钟点，不要直接当作出行时刻。城市语义优先用 `stations` 展开两端后分别查；只有
用户明确接受“从同城另一站出发”时才加 `--same-city`。

`search` 的 JSON 是对象，方案在 `plans[]`，字段用 camelCase。读数时以
`plans[].legs[]` 为准：

- `travelDate` 是目标日，`dataAsOf` 是实际使用的快照日
- `legs[].train`、`from`、`to`、`depart`、`arrive`、`serviceDate`
- `durationMinutes`、`transfers`、`tight`
- `arrive` 文本里的“次日 / 第 N 天”要保留
- `notice`、`staleNotice`、`discoveryNotice` 要转述；`count` 为 0 时不要只报“没有”

`staleNotice` 非空说明目标日没有快照，结果来自邻近日期，不能据此断言无车。
先加 `--sync` 补目标日快照后重跑；确实仍为空，再进入放宽步骤。

缺少目标日期的快照时，CLI 默认只读。需要刷新时加 `--sync`（会联网），或先运行
`yizhuan snapshots sync --date ...`。把“离线时刻表可行”和“12306 已核验”分开说。
如果目标日已有快照但用户明确说数据过旧、临时加开或刚调整运行图，运行
`yizhuan snapshots sync --date ... --force --budget 4` 忽略 TTL 和失败退避后重查；
它仍受预算限制，也不会抢占正在执行的任务。整日时刻表来自路路通，12306 只负责
单趟停站、开行状态与在线余票 / 票价增强。
用户明确只问“这些车还开不开”时，再用 `snapshots status` 主动核验该站发车；
不要把状态核验结果当成完整时刻表。
入选方案在联网可用时再去掉 `--no-verify` 重跑一次；结果有变化就告诉用户。

### 三种搜索模式

- `search` 默认 `normal`：分层标签搜索，适合大多数“帮我排个方案”。
- `multi`：多换乘束搜索，默认最多 3 次换乘；普通模式组合不够、或用户明确愿意多换乘时用。
- `split`：先算一个最优方案，再把其中的高铁 / 动车段拆成更短区间；适合比较“多段换乘是否更便宜 / 更灵活”。

`multi` 和 `split` 也必须遵守用户的时间窗、车型、换乘次数和预算约束。拆段不是把两段
独立行程合成一张联程票；用户要“先去 A 再去 B”时仍然分别查。

### 只查直达

用户说“不要换乘”“只看直达”时：

```bash
yizhuan direct --from 北京南 --to 上海虹桥 \
  --date 2026-12-12 --before 18:00 --json
```

`direct` 不展开换乘。注意它的最晚出发参数是 `--before`，不是 `search` 的
`--depart-before`；还支持 `--arrive-after`、`--arrive-before`、`--same-day`、
`--next-day`、`--max-arrival-days`、`--types`、`--top`。

它的 JSON 是**数组**，每个元素就是一条方案，不再包一层 `plans`；字段用 snake_case：
`duration_minutes`、`transfer_count`、`arrival_day_offset`、`high_speed_legs`、
`legs[]`。`transfer_count` 应为 0。初次筛选可加 `--no-discover` 避免按查询补全。

### 多换乘束搜索

普通 `search` 的最高换乘次数不够，或用户接受“多换几次但能到”时：

```bash
yizhuan multi --from 北京 --to 敦煌 \
  --date 2026-12-12 --max-transfers 3 --overnight --json
```

常用约束：`--min-transfer`、`--slack`、`--transfer-station`、`--must-pass`、
`--ban`、`--same-city`、`--overnight`、`--profile`。其中 `--overnight` 把单次
等待放宽到 12 小时、总时长放宽到 48 小时；不加时不要假设可以隔夜。

`multi` 的 JSON 是对象，方案在 `plans[]`，字段用 snake_case：
`duration_minutes`、`transfer_count`、`arrival_day_offset`、`high_speed_legs`、
`legs[]`（`legs[]` 内是 `code`、`from`、`to`、`depart`、`arrive`、`service_date`）。

### 拆段替换

用户想比较“先到中间站再换乘”是否比一张直达票更合适时：

```bash
yizhuan split --from 北京南 --to 上海虹桥 \
  --date 2026-12-12 --top 20 --json
```

`split` 会先找出一个可行方案，再把其中的高铁 / 动车段拆开替换。读结果时重点看
`plans[].legs[]` 的分段、`duration_minutes`、换乘等待和 `transfer_count`；它的
JSON 字段也是 snake_case。分段多不等于更便宜，票价未核验时不要替用户下结论。

## 无结果与放宽

按顺序试，每步只放宽一个条件：

1. `yizhuan hubs 出发 目的 --json` 看共同枢纽
2. 提高 `--max-transfers`，或加 `--overnight`
3. 放宽出发、到达时间窗，或比较前后一天
4. 换同城站、改城市、拆成两段
5. 仍无解就说明限制在哪，给可执行的替代方向

不要用想象的车次补空。

## 票价、余票与正晚点

```bash
yizhuan online G35 --date 2026-12-12 --from 北京南 --to 上海虹桥 --json
```

这条命令由 CLI 直连 12306，需要网络；上游失败时会返回不可用，不影响离线搜索。
票价只在成功返回时引用，失败就明确说“未核验票价”，不要估算。时刻表可行不等于有票。
用户把预算当硬约束时，未核验票价就不能说“在预算内”。

加 `--seat-change` 会查同车分段（车内换座）：CLI 先从本地停站枚举切分点，再逐段
查余票，两段都有票才返回。它需要本地停站数据；缺数据时先查 `stops` 或同步快照。

### 只看有票

用户要求“只看有票”时，先离线筛出候选，再对候选的每一段运行 `online`：

- 只有明确返回有票的区间才算已确认；上游失败、超时或还没查询的区间都标“未核验”，
  不能当成无票，也不能因为没查到就丢掉方案。
- 一个方案有多段时，每段都有票才算“全程有票”；部分有票要说明是哪一段。
- 查询成本高时先查最可能入选的 2–4 个方案，并说明还有哪些没有核验，不要假装已经
  筛选完整。
- 余票会变化；给结论时写清查询时间，并建议出发前再查一次。

## 数据、快照与运维

这些命令不是每次规划都要跑。用户问“数据新不新”“为什么查不到”“帮我同步/更新”
时再用。默认先跑只读盘点，再决定是否写入。

### 数据规模与来源

- `yizhuan info --json`：数据目录、版本、站点与车次规模。
- `yizhuan stats --date ... --json`：时刻表载入统计；指定日期后按快照窗口统计。
- `yizhuan data-check --json`：只读校验时刻表、站名、经纬度、站台和清单。
  `--write-manifest` 会生成清单，先征得用户同意。
- `yizhuan provenance --json`：盘点同城接驳、手动补站、站台等派生数据的来源、
  优先级、核验时间和版本；支持 `--kind`、`--source`、`--key`、`--all`。

### 快照

- `yizhuan snapshots list --json`：看已有哪些服务日。
- `yizhuan snapshots plan --date ... --json`：只盘点新鲜 / 过期 / 退避状态，不入队、不联网。
- `yizhuan snapshots enqueue --date ...`：把缺失或过期的服务日写入刷新队列，不联网。
- `yizhuan snapshots sync --date ... --budget 4`：盘点、入队并用路路通离线包刷新；
  会联网并写入。`--force` 忽略 TTL 和失败退避，仍受预算限制。
- `yizhuan snapshots station 北京南 --from ... --to ... --json`：读按站按日发车索引。
- `yizhuan snapshots status --date ... --station ... --json`：主动核验 12306 开行状态；
  默认只核验过期项，`--force` 重核，`--budget 0` 只盘点。结果写逐车状态表。
- `yizhuan snapshots train <车次> --date ...`：单趟局部同步，只补或校正一趟车的停站。
- `yizhuan snapshots discover --date ... --from ... --to ...`：用 12306 车站大屏补全
  查询站对缺失的车次；默认预算 4。
- `yizhuan snapshots identity --date ...`：为已核验车次补 12306 `train_no`，并导入站名电报码。
- `yizhuan snapshots discovery-stats --json`：只读统计按查询补全的产出、跳过原因和重查效果。
- `yizhuan snapshots render --runtime <离线目录> --date ...`：解析路路通离线包并渲染
  某日时刻表正文，不写数据库；输出是正文，不是 JSON。
- `yizhuan snapshots prune`：删除保留窗口之外的快照、账本和过期状态。会删数据，
  执行前必须向用户确认范围。

`snapshots sync`、`status`、`train`、`discover`、`identity` 默认写本机 state，不接受
仓库种子目录作为写入目标。快照窗口默认带回看 2 天，`--days` 控制最晚到达日。

### 数据包导出与导入

- 公开仓库不分发真实数据。仓库根目录 README 的“数据源”一节有一份可直接保存的
  `source.json`，可以引导用户复制；数据许可仍由用户自行确认，用户也可以使用自己的
  来源。
- 先运行 `yizhuan data source show --json` 看是否已配置。没有配置时，可以用 README
  的 `source.json`，或请用户给出自己的 `source.json` URL，确认后再保存：

  ```bash
  yizhuan data source set https://example.com/source.json
  ```

  保存前 CLI 会联网读取并校验 `source.json`；失败不会覆盖旧设置。常用命令是
  `yizhuan data source show`、`data source check`、`data source set --file <本地文件>`
  和 `data source clear`。`check` 只探测版本地址与镜像，不保存设置。不要猜测或拼接
  上游地址。保存后运行 `yizhuan update --apply`，即可从空目录初始化。
- 用户没有数据源、但有朋友分享的完整数据包时，可以用 `data import`。导入会写入
  本机 state，先说明再执行：

  ```bash
  yizhuan data import --from <数据包目录>
  ```

- 整包可以包含 `state/`（或根目录的 `manifest.json` + JSONL）和 `base/`。导入会先
  校验 manifest、SHA-256、行数、`base/数据清单.json`、数据版本和服务日，再写临时
  目录并整体替换；目标目录非空时默认拒绝，确认覆盖后才加 `--force`。
- 朋友之间分享完整数据包：

  ```bash
  yizhuan data export --profile seed --date YYYY-MM-DD \
    --data-dir <本机数据目录> --out <数据包目录> --with-base
  ```

  不加 `--with-base` 只导出状态种子，仍可导入，但缺少 `base/` 时搜索没有时刻表
  正文。导出要求 `base/` 的数据版本和服务日与快照一致；不一致时先更新数据目录。
- `yizhuan data export --profile candidate ... --base <种子目录>`、`data diff`、
  `data merge`：仅维护者使用；候选批次只含高置信增量，diff 不信任导出器过滤，
  合并前必须逐条确认冲突。普通用户不需要这些命令。
- 种子包含站点身份、基线快照元数据、结构化车次 / 停站和车次身份，不含
  `train_override.text`、逐车状态、查询历史、Cookie 或账号。
- 导出只读源库并要求 schema 已是当前 v12；导入失败时不会留下半成品目录。

### 更新时刻表

`yizhuan update` 默认 dry-run：下载、解析并报告差异，不写数据。只有用户明确要求
写入时才加 `--apply`；写入会自动快照，校验失败回滚。常用参数：

- `--date YYYY-MM-DD`：开行日期，默认本地今天。
- `--with-temp` / `--no-temp`：是否从 12306 补录临客。
- `--no-new-stations`：不自动新建车站。
- `--cache-dir`：路路通离线包缓存目录。

更新和同步都可能访问外网。代码和 APK 不内置上游地址；README 的“数据源”一节提供
一份可直接使用的 `source.json`。先运行 `yizhuan data source show --json`。未配置时
可以用 README 的配置，或请用户提供自己的 `source.json` 并用 `yizhuan data source
set` 保存；用户主动提供完整数据包时才改为 `data import`。不要在回复里展开用户私有
的来源地址；README 已公开的地址可以引用。失败时先说明是网络、上游还是本地数据问题，
不要反复重试同一个写入命令。

## 写入与错误处理

规划阶段默认只读；`search --sync`、`snapshots sync/enqueue/prune/train/discover/identity/status`、
`update --apply`、`data-check --write-manifest`、`data export`、`data import` 会写本地
数据或输出目录，执行前先在回复里说明将要改变什么。删除类命令（`snapshots prune`）
尤其要先确认。

所有查询和盘点命令加 `--json`；需要参数错误也返回 JSON 时设 `YIZHUAN_JSON=1`。
退出码 `2` 表示参数错误，读 `code=invalid_args`，按 `usage` 修正后重试，不要原样重试；
退出码 `1` 表示运行失败，读 `code=command_failed`，说明缺数据、网络或磁盘原因，再决定
是否同步、更新或改日期。不要解析 `message` 文案，稳定字段是退出码和 `code`。

## 返程与多段

返程和多目的地分别查，不要把两段搜索说成一张联程票。给换乘缓冲时说明假设；
同站换乘优先，跨站要留出市内移动时间。

## 呈现

先给一句结论，再给 2–3 个方案，最多 4 个。每个方案写：

- 日期与车次、出发 / 到达站、出发 / 到达时间（跨日标注）
- 总时长、换乘次数、关键等待
- 票价（仅已核验时）
- 适合谁、风险或限制

最后只问一个能继续收敛的问题，例如“如果必须 12:00 前到，我按这个条件再查一轮；
还是更看重少换乘？”

用户改条件时保留已确认槽位，只重跑受影响的部分，不重复问已经回答过的信息。
不要把整段 JSON 或命令输出贴给用户，只摘录结论和关键字段。
