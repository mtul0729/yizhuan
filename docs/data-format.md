# 数据文件格式与校验

公开仓库只附带 `manual` 和 `public-knowledge` 来源的数据文件；从 12306、
路路通或其派生计算得到的文件标为 `source-required`，不随公开仓库或公开构建
分发。导入后的可写副本在 `~/.local/state/yizhuan/data`。网页构建会把数据
复制到 `packages/ui-web/dist/data/`，这个目录是产物，不要手改。

## 结论：`.txt` 可以继续用，但要分清两类文件

**合理的部分**：时刻表本质是逐行、Tab 分隔的表格；纯文本可直接 diff、
Brotli 压缩率高、无运行时依赖，也方便非程序员维护少量覆盖文件。当前
3.7 MB 时刻表在 CLI 里一次加载加查询约 1–2 秒，不构成性能问题。

**不合理的部分**：`.txt` 只说明“文本”，没有说明分隔符、列、编码和版本；
生成数据与手工覆盖文件混在一起；CRLF/BOM 不统一；解析器遇到坏行只跳过。
所以问题不在扩展名，而在缺少格式契约和校验。

**格式约定**：保留 `.txt` 作为交换格式，配清单、校验和本文档；生成的大文件用
`.tsv`，手工维护的小文件继续用 `.txt`。不要用缩进 JSON：体积更大、解析更慢，
也不利于逐行处理。按日期变化的快照写入单个 SQLite，不落 `.txt`。

## 文件清单

| 文件 | 来源 | 分发 | 性质 | 格式 |
| --- | --- | --- | --- | --- |
| `列车时刻表.txt` | `lulutong` | 用户数据源 | 自动生成，禁止手改 | 头部若干行 + 空行 + 车次行 + 每站 `站名<Tab>到达<Tab>出发` |
| `snapshots.db` | `computed` | 不发布 | 自动生成，按需同步 | SQLite；`dated_snapshot` 存服务日快照，`station_departure` 存按站按日索引，`train_service_status` 存逐车开行状态，`service_day` / `refresh_job` 存同步账本，`discovery_*` 存补全观测 |
| `站台信息.txt` | `lulutong` | 用户数据源 | 自动生成 | `车次<Tab>站名<Tab>站台号` |
| `车次双编号.txt` | `lulutong` | 用户数据源 | 自动生成 | 说明行 + `车次A<Tab>车次B` |
| `车站补充.txt` | `manual` | 公开 | 可选，手工维护 | 每行一个站名；时刻表暂时没有、但应进入联想的站 |
| `车站排除.txt` | `manual` | 公开 | 可选，手工维护 | 每行一个站名；保留车次引用，但从联想和同城索引隐藏 |
| `同城车站.txt` | `computed` | 用户数据源 | 派生数据，可人工修正 | `车站1<Tab>车站2<Tab>间隔分钟` |
| `同城车站-公开知识.txt` | `public-knowledge` | 公开 | 人工整理，可随仓库发布 | `#` 注释 + `车站1<Tab>车站2<Tab>间隔分钟` |
| `同城换乘时间.txt` | `12306` | 用户数据源 | 派生数据，可人工修正 | `#` 注释 + `车站A<Tab>车站B<Tab>分钟<Tab>起效日期<Tab>失效日期` |
| `假同城车站.txt` | `manual` | 公开 | 手工维护 | `车站1<Tab>车站2`，用于排除误判同城 |
| `普速卧铺规则.txt` | `manual` | 公开 | 手工维护 | `#` 注释 + `键=值`，值可用逗号分隔 |
| `手动停靠站.txt` | `manual` | 公开 | 手工维护，更新时保留 | `车次<Tab>站名<Tab>到达<Tab>出发<Tab>天数` |
| `数据清单.json` | `computed` | 公开 | 自动生成 | `schemaVersion`、`dataVersion`、`serviceDate`、`files[]`（含 size、SHA-256、source、distribution） |

`同城换乘时间.txt` 由 `scripts/fetch-12306-relay.mjs` 从 12306
`queryLCtime` 拉取 `relay_time` 生成，日期使用 `yyyyMMdd`。它只保留
当前站全集（时刻表站 + `车站补充.txt` - `车站排除.txt`）中存在的车站，
跳过同站换乘，双向取较大值。接入时
`同城车站.txt` 的完整本地值优先；本地缺失时使用可公开发布的
`同城车站-公开知识.txt`；再缺才使用本表；三者都没有时不自动配对，未收录的
站对需要人工补表。`scripts/gen-samecity-table.mjs` 只用于维护者离线生成完整
表，依赖另行准备的坐标数据，不参与运行时加载。`假同城车站.txt` 的人工排除
始终最高优先级。`同城车站-公开知识.txt` 只包含常见城市的公开地理关系和保守
估算，分钟数加 5 分钟缓冲后向上取整到 5 分钟，不是 12306 或路路通的接口
快照。

`火车站经纬度.txt` 也不由更新器生成。维护者用 Geofabrik 中国 OSM extract
（`railway=station/halt`）和 Wikidata 快照离线运行
`scripts/gen-station-coordinates.mjs` 重建：

```bash
osmium tags-filter china-latest.osm.pbf n/railway=station,halt -o china-rail.osm.pbf
osmium export china-rail.osm.pbf -f geojsonseq -o china-rail.geojsonseq
bun scripts/gen-station-coordinates.mjs \
  --osm china-rail.geojsonseq \
  --wikidata wd-stations.json \
  --db ~/.local/state/yizhuan/data/snapshots.db \
  --overrides 火车站坐标补充.txt \
  --report /tmp/station-coords-report.tsv
```

站点全集仍来自时刻表 + `车站补充.txt` - `车站排除.txt`，坐标只补属性、不新增
站；同名多候选按 1 km 聚类，仍有多簇时拒绝匹配并写入报告，不猜坐标。生成结果
只作为 `scripts/gen-samecity-table.mjs` 的离线输入，不进入数据清单，也不参与
运行时加载；含 © OpenStreetMap contributors 的数据，按 ODbL 使用，Wikidata
部分为 CC0。
`--overrides` 是维护者本机的人工覆盖表（`站名<Tab>经度,纬度`），只用于 OSM 和
Wikidata 都还没有的新站。
原始 extract 和 Wikidata 快照只在本机使用，不提交进仓库。用户不需要申请任何
地图 key，也不需要在本地重建这份数据。

日期化快照按“列车始发日”存放，不是旅客上车日。查询某天 `D` 时，
加载器只读取 SQLite 中 `[D-2, D+maxArrivalDays]` 范围内的快照，并把每份快照
平移到 `D 00:00 = 0` 的绝对分钟时间轴；因此 `D-1` 深夜始发、`D` 凌晨
上车的车次仍归到始发日。窗口内没有记录时，搜索回退 `列车时刻表.txt`
并在结果中标注实际快照日期。
如果主表为空但数据库里有可用快照，加载器会用离今天最近的快照建立基础站点表，
保证只同步了日期快照的新目录也能直接搜索。
窗口外的远期快照不会进入查询：它们既不参与车次合并，也不会拖慢搜索，
只占用磁盘空间；因此清理策略只需控制行数总量，不必担心窗口外数据影响
当前日期的结果。

日期快照由 `SqliteSnapshotStore` 维护。`service_date` 是主键，同一天重复同步
直接覆盖正文、车次数与取数信息，不会产生重复行；没有车次的快照拒绝写入。
浏览器不会打开 SQLite，也不下载快照文件：搜索请求由本机服务端处理，服务端读
`SqliteSnapshotStore`，只把方案结果返回页面。`GET /api/snapshots/window` 与
`GET /api/snapshots/nearest` 保留给盘点和调试。
这些接口的 `days`、`budget` 等整数参数只接受十进制整数；`0x2`、`1e1`、
`1.5` 都会返回 400。

快照正文保留时刻表格式，但允许在车次行之前写一行 `@cancelled`：

```text
@cancelled
G1
甲站	08:00	08:00
乙站	10:00	10:00
```

它表示“路路通明确停运”，不是删除该车。车次仍然留在快照里，离线查询直接
排除；联网查询会把它交给 12306 复核，只有 12306 明确返回运行时才恢复。
这样删除不会退化成“新快照缺行”，也不会因为上游临时停运而丢掉整趟车的停站。

日期快照正文同时携带稳定身份：车次行前写 `@train_no`，停靠站行追加第 4 列
三位电报码。

```text
@cancelled
@train_no 24000000G10L
G1
甲站	08:00	08:00	JIA
乙站	10:00	10:00	YIZ
```

身份来自 `train_identity` / `station_identity`，写入快照时补齐；身份晚到会回写
已存正文。快照只有一种读取格式。没有 `@train_no` 只表示这趟车尚未查到身份。

快照仓库与刷新账本共用一个数据库（默认 `<数据目录>/snapshots.db`，
可用 `TRAIN_SNAPSHOT_DB` 覆盖）：

```sql
dated_snapshot(service_date, text, train_count, data_version, fetched_at, source,
               revision, content_hash, station_index_revision)
train_schedule(service_date, train_code, train_no, cancelled, data_version,
               source, source_priority, revision)
train_stop(service_date, train_code, stop_sequence, station_name, station_code,
           arrival_minutes, departure_minutes)
station_departure(service_date, station_name, station_code, train_code,
                  dep_min, stop_seq, cancelled)
train_service_status(train_code, service_date, status, checked_at, source,
                     source_priority, snapshot_revision, attempts,
                     last_attempt_at, train_no)
train_identity(train_code, service_date, train_no, snapshot_revision, checked_at,
               source, source_priority)
station_identity(station_name, telecode, source, updated_at, source_priority)
service_day(service_date, status, source, data_version, train_count, fetched_at, error)
refresh_job(kind, key, state, priority, attempts, last_error, not_before, ...)
upstream_cache(namespace, key, value, fetched_at, expires_at)
train_override(service_date, train_code, train_no, text, source,
               source_priority, checked_at, revision)
discovery_audit(service_date, from_station, to_station, source, runs, cached_runs,
                queried, candidates, missing, attempted, created, updated,
                unchanged, skipped, skip_no_train_no, skip_not_in_sequence,
                skip_sparse_stops, skip_other, failed, request_failures,
                budget_skipped, last_remaining, last_at)
discovery_plan_effect(service_date, from_station, to_station, runs,
                      plans_before, plans_after, plans_added,
                      improved_runs, unchanged_runs, last_at)
derived_provenance(kind, key, source, source_priority, checked_at, data_version,
                   detail, run_id)
derived_provenance_state(key, fingerprint, updated_at)
```

建库与升级由 `crates/train-host/src/snapshots/schema.rs` 统一负责，用
`PRAGMA user_version` 记录 schema 版本（当前 v12）；TypeScript 侧不再维护
同一数据库的读写实现。

`train_schedule` / `train_stop` 是整日时刻表的权威结构：一行车次加逐站行，
分钟数从服务日 `00:00` 起算，跨日停站保留 `>= 1440` 的累计值。
`dated_snapshot.text` 只是可重建的物化缓存，用于导出、人工查看和旧工具回退；
搜索与按站索引都直接读表，不再解析正文。

`dated_snapshot.revision` 只在排班正文变化时递增；`content_hash` 是去掉身份
元数据后的正文 SHA-256。补齐 `@train_no` 或站电报码不改变时刻表，因此不升
revision、不让逐车状态失效；重复同步相同内容只刷新取数时间。

`train_override` 是单趟补全或校正的落点：`text` 存该车次的块正文（可选
`@cancelled` / `@train_no`，车次行与逐站行），写入时展开进
`train_schedule` / `train_stop`，读取表行即可得到合并结果。
它不改 `dated_snapshot.revision`，`revision` 只在该块内容变化时递增，因此校正
一趟车不会让当天其他车次的逐车状态失效。写入走
`SqliteSnapshotStore.writeTrainOverride`，同一事务内重写该日结构化车次与
`station_departure` 索引；清理快照时一并删除。覆盖只是 12306 的增量校订，
不替代整日表行。

`snapshots train <车次> --date` 执行单趟同步：用 12306 `train_no` 拉停站，与
合并后的正文逐站对比，缺车次新增、有差异才写覆盖，相同结果只刷新 `checked_at`。
停站不足两站、缺 `train_no` 或 12306 返回停站明显少于本地时一律跳过，保留本地
数据；站名只差“站 / 车站 / 火车站”后缀时沿用本地写法。

`snapshots status --date --station` 从 `station_departure` 取该站某日全部发车，
按 `RunStatus` 逐车核验 12306 开行状态，写入 `train_service_status`。默认只核验
过期项，按 `checked_at` 从旧到新排序；`--force` 忽略内存与持久化状态缓存，
`--budget 0` 只盘点待核验数量、不联网。输出中的 `remaining` 是受预算限制后
仍未核验的车次数；该命令不补整日时刻表，整日表仍来自路路通。

Web 搜索还会按查询站对补全：首次查 A→B 的某天时，用 12306 车站大屏分别查 A、
B 两站，取两站都出现的车次与快照对比；缺失车次逐趟拉停站，确认 A 在 B 之前后
写入覆盖。大屏结果放 `upstream_cache` 的 `station-board` 命名空间（默认 10 分钟，
按 `日期|发站|到站` 分键），单次最多补 4 趟。补全失败只记日志，不影响搜索；
`TRAIN_DISCOVERY=0` 可关闭。

`discovery_audit` 是按查询补全的观测表，不是搜索结果缓存。它按服务日、站对与
来源聚合运行次数、缓存命中和覆盖写入结果，回答“补全是否真的写入了、哪些车
未变 / 跳过 / 失败、预算是否卡住”。跳过原因分为缺 `train_no`、不经查询区间、
12306 停站明显偏少与其他四类。缺少原始原因的记录不做猜测回填，统计时以
`skipped` 与四项之和的差额单列。
`discovery_plan_effect` 只在换乘段补全后
确实重跑规划时记录方案数前后；直达补全发生在首次规划之前，不能为了观测额外
跑一遍搜索。两张表都不参与快照合并、搜索或 revision 判断，写入失败不影响查询。
用 `snapshots discovery-stats` 查看。

同步与手动更新都经过 `StagedSnapshotCommit`：解析完成后先暂存正文、逐车状态与
车次身份，成功时在同一个 SQLite 事务里按“正文 → 身份回填 → 状态 → 账本”提交。
暂存阶段拿不到真实 revision，状态行在提交时统一清空 `snapshot_revision` /
`train_no`，由 SQL 按当前快照与身份表回填。账本写入失败会连同正文、状态与身份
一起回滚；不存在“快照已换、账本仍指向过期车次”的中间状态。

`station_departure` 是 `train_stop` 的派生索引，不是第二份完整时刻表。它按规范化站名
（统一去掉“火车站 / 车站 / 站”后缀）记录各站发车，`dep_min` 是相对服务日
`00:00` 的绝对分钟，跨日车会大于 1440；终点站没有发车，因此不入索引。停运车
仍然保留，用 `cancelled` 标记。写快照时同步重建该服务日的索引；缺少索引的快照
在第一次按站查询时按 `dated_snapshot.station_index_revision` 惰性回填。索引可按
日期重建，`snapshots prune` 删除快照时会同步删除对应服务日的索引行。

`upstream_cache` 只存余票 / 票价这类短生命周期在线结果，按 `namespace + key`
隔离：整条在线结果默认 5 分钟，票价默认 6 小时。读取时过期即删除；它不参与
快照 revision、逐车状态或账本判断，也不能当成时刻表事实。

规划候选池不放进 `snapshots.db`。它由 CLI 和 Web 共用，落在用户缓存目录的
`~/.cache/yizhuan/planner/planner-cache.db`（可用
`TRAIN_PLANNER_CACHE_DB` 覆盖）。缓存作用域包含时刻表内容指纹、日期窗口、
搜索参数、卧铺规则和算法版本；默认 TTL 7 天、最多 4000 行。轮次前沿单独存
`planner_frontier_cache` 表，明文 TEXT 保存，默认 TTL 7 天、最多 24 份；键不含终点，
恢复后仍按当前终点重新组装候选。删除该缓存文件只会让下一次查询重新规划，
不影响时刻表、快照或逐车状态。

`train_service_status` 不是搜索结果缓存，而是按服务日变化的开行状态数据：
`status` 为 12306 的 `running / stopped / unknown`，`checked_at` 记录核验时间，
`snapshot_revision` 记录核验时的快照版本。快照正文变化后，revision 不一致的
状态在读取时自动失效。`running / stopped` 默认 10 分钟过期；`unknown` 表示网络
失败或未收录，作为 2 分钟负缓存落库，并累加 `attempts`。超过 7 天的状态随
`snapshots prune` 一起清理。查询由服务端直接读库，浏览器不接触状态层。

`source_priority` 解决多来源冲突：12306 为 100，路路通为 20。写入时只有
“来源优先级不低于现有行”才允许覆盖；`unknown` 负缓存不能覆盖已有的确定状态。
因此路路通可以写入低优先级停运 tombstone，但 12306 的 `running` 能把它恢复，
12306 的 `unknown` 不会把停运误洗成未知。读取状态层时也只有 12306 来源算权威，
路路通状态不会阻止下一次在线复核。搜索期屏蔽使用
`service_date:base_train_code`，同一显示车次在不同服务日不会互相误杀。

`train_identity` / `station_identity` 同样带 `source_priority`：人工 400、
12306 100、路路通 20；写入时按来源赋值，来源未知为 0。

`derived_provenance` 记录派生数据“谁写的、何时核验、基于哪版数据”，不是搜索
缓存。`kind` 为 `city-link`（本地或 12306 接驳，按站对）、`city-link-source`
（按来源汇总）、`manual-stop`（`手动停靠站.txt` 每行一条）、`platform` 或
`station`。优先级为人工 400、本地接驳 300、12306 官方接驳 80、路路通 20、
自动估算 10、未知 0。`city-link-source` 与自动估算只按来源聚合，避免为规则
推导出的几千条边逐条落库；`detail` 保存分钟数、补站行号 / 到发时刻、接驳
站对数或站台条数 / SHA-256 / 文件大小。

`derived_provenance_state` 只保存整批内容指纹。指纹不变时重复载入不写库，也
不刷新 `checked_at`；变化时 upsert 本次记录，并按 `run_id` 删除本次未出现的行。
审计写入失败只记日志，不影响查询或补站保存。

`train_identity` / `station_identity` 保存稳定身份：前者按“显示车次号 + 服务日”
记录 12306 内部 `train_no`，并绑定快照 revision；后者按站名记录 3 位电报码。
`snapshots identity --date YYYY-MM-DD --budget N` 只对已经核验过的车次按前缀补
`train_no`，不枚举全国车次；站码从路路通 `station_name.js` 导入。两张表是采集
与版本判断的索引，写入后会同步落到快照正文；站码变化会重写全部已存快照。

Web 搜索在服务端完成 12306 核验后直接写同一份逐车状态；浏览器只读，没有状态
回写接口。服务端按当前快照与身份表填 `snapshotRevision` / `trainNo`，状态始终
关联到写入时的快照版本。

```bash
# 只盘点本地快照，不联网
yizhuan snapshots list --data-dir data/base

# 按乘车日窗口有限刷新；预算与 TTL 防止放大成全量抓取
yizhuan snapshots sync --date 2026-12-05 --days 4 --budget 4

# 忽略 TTL 与失败退避，强制重抓整窗；仍受预算限制
yizhuan snapshots sync --date 2026-12-05 --force --budget 4

# 主动核验某站某日发车的 12306 开行状态；0 预算只盘点
yizhuan snapshots status --date 2026-12-07 --station 北京南 --budget 24

# 查询前显式同步同一窗口，再按刷新后的快照搜索
yizhuan search 北京 上海 --date 2026-12-05 --sync

# 一次比较多个乘车日；结果按日期分组，不合并不同日期的同号车
yizhuan search 深圳 乌鲁木齐 --dates 2026-12-07,2026-12-08,2026-12-09

# 只同步一趟车的停站，写入按车次覆盖
yizhuan snapshots train G1 --date 2026-12-07

# 查询某站在服务日区间内的发车（默认今天前 2 天到后 7 天）
yizhuan snapshots station 深圳 --from 2026-12-07 --to 2026-12-09

# 手动预建：从起始日覆盖 6 天（窗口另含回看 2 天），单次最多 2 个；失败只记账
yizhuan snapshots sync --date 2026-12-05 --days 6 --budget 2

# 手动清理：删掉 3 天前的过去快照，未来日期全部保留，且至少留最新 1 份
yizhuan snapshots prune --keep-past 3

# 查看按查询补全的产出、失败与换乘重查效果；只读，不联网
yizhuan snapshots discovery-stats --from 2026-12-01 --to 2026-12-31

# 盘点派生数据来源；--all 显示全部，--kind manual-stop 只看人工补站
yizhuan provenance --kind manual-stop --all
```

数据库不会被网页构建复制。构建产物只有页面、样式和基础数据；快照、逐车状态
与账本留在服务端 `snapshots.db`，不生成按日 txt，也不生成虚拟路径。

没有后台预建开关；需要预建时调用
`POST /api/snapshots/sync`，或手动执行 `snapshots sync --date <起始日> --days N`。
清理用 `snapshots prune` 的 `--keep-past`、`--keep-future`、`--keep-min` 控制。
按需查询仍会在快照缺失或超过 TTL 时同步当前窗口。
`snapshots sync --force` 只绕过 TTL 和失败退避，不绕过 `--budget`，也不会抢占正在
执行的任务。整日时刻表主源仍是路路通；12306 用于单趟停站、开行状态和在线增强。

## 数据源描述文件（`source.json`）

`source.json` 只负责定位离线数据。`schema` 固定为 `1`，只允许两种形状，
且至少存在一种：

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

不写 `origins`、`sha256`、`mirrors`、`dataUrls`，也不接受 schema 2 或未知
字段。`lulutong` 由版本文件的 `dataUrl` 指向当前增量包，`sha256` 由版本文件
按候选包提供；`package.url` 直接指向完整数据包 zip。两者同时存在时默认走
增量更新，完整包只作为唯一来源或显式导入。

12306 在线查询不属于数据源：它是应用内置能力，默认关闭，用户在设置页显式
开启后才访问 12306。公开代码内置 12306 默认入口，私有部署可用
`YIZHUAN_12306_KYFW_ORIGIN`、`YIZHUAN_12306_MOBILE_ORIGIN`、
`YIZHUAN_12306_SEARCH_ORIGIN` 和 `YIZHUAN_12306_WEB_ORIGIN` 覆盖。

用户可以保存一个 `source.json` 地址、用本地文件注册来源，或直接粘贴内容。
设置文件是状态根的 `数据源.json`，与 `data/` 同级：

```json
{
  "schema": 1,
  "url": "https://example.com/source.json",
  "config": {
    "schema": 1,
    "lulutong": {
      "versionUrl": "https://example.com/android.ver"
    }
  }
}
```

`url` 与 `path` 二选一：`url` 是远端地址，`path` 是本地 `source.json` 的
绝对路径。两者也可以都省略，只保存 `config`，表示客户端直接粘贴了
`source.json` 内容；这种内联来源不访问远端配置。读取本地文件时不联网，且每次
更新都重新读取，编辑地址后立即生效；其余情况下 `config` 保存最近一次校验成功
的完整配置。地址只接受 `http/https`。

`lulutong` 下载增量包后走原有物化流程；版本文件缺少 `sha256` 时在更新日志
记录实际哈希。`package` 下载整包、计算 SHA-256、解包后调用
`data import --force` 的同一实现，并在本机记录首次导入的指纹，后续内容变化
会提示用户。日志只输出协议与主机，不输出可能带令牌的完整路径。所有来源都
允许数据目录为空：首次更新会把空目录当作初始化，而不是要求用户先准备一份
整理好的完整数据包。

## 完整数据包（本地导出，私下分享）

公开仓库不附带时刻表、站台和完整同城表等上游派生数据，也不提供数据
下载。首次使用不需要完整数据包：配置带 `lulutong` 段的数据源后，
`yizhuan update --apply` 可以从空数据目录生成时刻表、站台和双编号。
完整数据包是可选的离线加速和私下分享方式；已有数据的人可以用
`data export --with-base` 导出。公开仓库只保留公开知识、人工维护文件、
导出 / 导入代码和数据格式。

完整数据包 = 状态种子 `state/`（或根目录的 `manifest.json` + JSONL）+ 可选的
`base/` 静态参考文件。`base/` 包含 `列车时刻表.txt`、站点补充 / 排除、
站台、同城关系和规则文件，以及 `数据清单.json`。导入时先校验状态包的
manifest、SHA-256、
行数和 `bundleId`，再校验 `base/数据清单.json`、文件大小 / 哈希、数据版本与
服务日是否一致，最后写临时目录并整体替换目标目录。

状态种子把 `snapshots.db` 的结构化事实投影成可 diff、可审计的文本：

```text
state/
├── manifest.json
├── station_identity.jsonl
├── dated_snapshot.jsonl
├── train_schedule.jsonl
├── train_stop.jsonl
└── train_identity.jsonl
```

`manifest.json` 是唯一入口，字段使用 camelCase：

- `bundleSchemaVersion`：种子包布局版本（当前 1），与数据库 schema 分开演进。
- `stateSchemaVersion`：对应的 `snapshots.db` schema（当前 12）。
- `kind`：`seed` 是维护者审核后的完整基线；`candidate` 是普通实例导出的
  高置信增量批次，必须带 `baseBundleId`。
- `bundleId`：`sha256:` 前缀，覆盖布局版本、schema 版本和按表名排序后的
  `name + sha256`，不覆盖 `generatedAt`。
- `baseBundleId`：候选批次指向基线；完整种子为空。
- `generatedAt`、`dataVersion`、`serviceDate`：导出时间、时刻表版本和唯一基线服务日。
- `tables[]`：每张表的 `name`、`file`、`rows`、`size`、`sha256`。

每个 `.jsonl` 一行一个 JSON 对象，字段名与 SQLite 列名一致；读取器拒绝 BOM、
CRLF、空行、缺字段、多字段和非法 JSON。完整种子固定包含 5 张表：

| 表 | 内容 |
| --- | --- |
| `station_identity` | 站名到三位电报码，及来源、更新时间、来源优先级 |
| `dated_snapshot` | 唯一基线服务日的元数据；`text` 不入种子，导入时由结构化表行物化 |
| `train_schedule` | 每个车次的 `train_no`、停运标记、来源和 revision |
| `train_stop` | 逐站停靠，`stop_sequence` 从 0 连续递增 |
| `train_identity` | 已核验车次的 12306 `train_no`；`snapshot_revision` 导入时绑定基线 revision |

完整种子不包含 `train_override.text`、`derived_provenance`、逐车开行状态、
查询历史、`run_id`、Cookie、账号或 `station_departure`。`station_departure`
导入后从 `train_stop` 重建；结构化表行是事实源，覆盖块只作为审核证据。

导出只读打开本机状态库，要求 schema 已经是当前 v12，不会顺手迁移源库；先写
临时目录，再整体替换输出目录，非空目录需要 `--force`。导入只接受空库，校验
manifest、文件大小、SHA-256、行数、`bundleId`、基线日、主键、停站序号、电报码
和正文内容哈希后，在单个事务里写入并重建按站索引。

```bash
# 导出完整数据包（状态 + 静态参考文件）
yizhuan data export --profile seed --date YYYY-MM-DD \
  --data-dir <本机数据目录> --out <数据包目录> --with-base

# 导入本机 state（默认 ~/.local/state/yizhuan/data）
yizhuan data import --from <数据包目录>

# 目标目录非空时显式覆盖
yizhuan data import --from <数据包目录> --force

# 只导入状态种子到显式数据库
yizhuan data import --from <数据包目录>/state --db /tmp/yizhuan/snapshots.db
```

`data export` 的默认输出目录是 `artifacts/state`，该目录已被 Git 忽略。
`--with-base` 会检查 `base/` 的数据版本和服务日与导出的快照一致；不一致时先
更新数据目录再导出。`data import` 是可重复的本地初始化步骤，不是每次查询都要
跑。导入后的库可以直接用于 `search --date`、`snapshots list` 和按站查询，
不需要先联网。

### 候选批次与人工合并

普通运行实例只导出可复核的增量，不导出整日快照、逐车状态、查询历史、Cookie
或账号信息。候选批次固定包含 3 张表：

```text
candidate/
├── manifest.json
├── station_identity.jsonl
├── train_identity.jsonl
└── train_override.jsonl
```

候选批次的 `baseBundleId` 必须指向导出时使用的完整种子。导出器会过滤掉与
种子完全相同的行，但 diff 仍以种子为准重新校验来源、优先级、主键和正文，
不信任导出器的过滤结论。维护者流程：

```bash
# 从本机状态库导出候选批次
yizhuan data export --profile candidate --date 2026-12-06 \
  --base artifacts/state --out artifacts/candidate

# 只读审核；--json 输出完整明细
yizhuan data diff --seed artifacts/state --candidate artifacts/candidate

# 逐条确认 conflict 后合并成新的完整种子
yizhuan data merge --seed artifacts/state --candidate artifacts/candidate \
  --out artifacts/state-next \
  --accept-conflict station_identity:乙站
```

`data diff` 输出 `add`、`update`、`same`、`conflict`、`stale`、`invalid`、
`ignored`。`ignored` 只表示种子有、候选没有，不是删除；要删除数据必须在完整
种子中显式处理。`stale`、`invalid` 和未确认的 `conflict` 会阻止合并。

`data merge` 只生成新的完整种子目录，不修改原种子或本机状态库。合并会把
`train_override.text` 展开为 `train_schedule` / `train_stop` 表行，并重新
物化 `dated_snapshot.text`；新种子仍可用 `data import` 导入空库，或用
`data export --with-base` 重新导出完整数据包。

## 数据来源与可信度层级

数据分四类来源，冲突按固定顺序合并；短时缓存不是来源，不能当时刻表事实。

| 来源 | 覆盖内容 | 进入方式 | 层级 |
| --- | --- | --- | --- |
| 路路通离线包（`an.db` + `android.ver`） | 时刻表正文、站名索引、站台、双编号 | `update` 全量或 `snapshots sync` 按日物化；版本比对 → 临时目录验包 → 解析 → 车次数骤降拒写 → 备份 → 覆盖 | 基线正文 |
| 12306 只读接口 | 开行 / 停运 / 临客、站名电报码、余票 / 票价 / 折扣 / 积分 / 正晚点 | 服务端按需请求，不登录；浏览器与 CLI 不直连 | 开行状态 100 |
| 公开知识整理 | `同城车站-公开知识.txt` | 随仓库发布；只补完整同城表缺失的站对 | 本地次高 |
| 人工维护文件 | `手动停靠站.txt`、`假同城车站.txt`、`普速卧铺规则.txt` | 随仓库发布；`editable` 文件升级时保留 | 本地最高 |

合并规则：

- 逐车开行状态按 `source_priority` 比较，12306 为 100、路路通为 20。低优先级
  不能覆盖高优先级，`unknown` 不能覆盖确定结论。读取时只有 12306 算权威，
  路路通停运只是低优先级 tombstone，会放行下一次在线复核。
- 同城接驳五级：`假同城车站.txt` 人工排除 > `同城车站.txt` 完整本地表 >
  `同城车站-公开知识.txt` 公开知识子集 > `同城换乘时间.txt`
  （12306 `relay_time`，只补缺不覆盖）；未收录的站对不自动配对。
- 日期快照优先于 `列车时刻表.txt`：命中服务日窗口就用快照；窗口缺失才回退
  主表，并在结果里标注实际快照日期。12306 只改开行状态，不改写正文。
- `upstream_cache`、进程内 TTL 与 `train_service_status` 的过期判断都不是来源：
  它们只决定何时重新取数，过期即失效，不能写回 `列车时刻表.txt` 或快照正文。

**已知缺口**：数据文件已有文件级 `source / distribution`，同城接驳也记录逐边
来源；但逐行 `checked_at`、人工改动的责任人，以及站台和手动补站的统一审计字段
仍未补齐。时刻表正文实际只有一个来源，12306 `queryByTrainNo` 尚未作为通用正文
校正来源。

## 共同约定

- 编码：UTF-8；读取器容忍 UTF-8 BOM、UTF-16 和 GBK，但新写入统一用 UTF-8。
- 换行：现有文件多为 CRLF；读取器同时接受 CRLF、LF、CR。
- 分隔：列一律用 Tab，不用逗号或连续空格。
- 注释：以 `#` 开头的行忽略；空行忽略。
- 时间：`HH:mm`；跨天由车次内时刻回绕推断，必要时在 `手动停靠站.txt`
  用天数列或 `次日 00:30` 显式标注。
- 生成文件不要手改；要补数据时改 `手动停靠站.txt` 等覆盖文件，避免下次
  更新被冲掉。

## 校验与发布

```bash
# 只读检查：解析全部数据，报告清单缺失、哈希不一致和坏行
yizhuan data-check --data-dir data/base

# 首次给现有数据目录生成清单
yizhuan data-check --data-dir data/base --write-manifest

# 发布前严格模式：清单缺失或解析告警都返回非零
yizhuan data-check --data-dir ~/.local/state/yizhuan/data --strict

# 更新流程会自动生成清单；apply 失败会回滚
yizhuan update --apply
```

`数据清单.json` 只覆盖 3 个随版本更新的生成文件：时刻表、站台、双编号。
清单项从 `schemaVersion: 2` 起同时记录 `source` 和
`distribution`；`source-required` 项不得进入公开产物。手工覆盖文件和公开知识
文件不绑定数据版本，更新时不会被清单拦住。

网页构建会把清单一起复制到 `dist/data/`；页面加载时校验版本和文件存在性，
CLI 的 `data-check` 另外校验大小和 SHA-256。`snapshots.db` 不进入
`数据清单.json`：数据库可缺省，缺省时构建仍成功，查询回退主表并显式提示。
