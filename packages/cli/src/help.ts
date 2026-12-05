/** CLI 帮助文本：总览与各子命令。 */
import { DEFAULT_TYPES, VERSION } from './cliSupport';

export function printHelp(topic?: string): void {
  if (topic === 'search') {
    process.stdout.write(`用法：yizhuan search <出发站> <目的站> [选项]

时间与筛选：
  --depart HH:MM          最早出发（默认 00:00）
  --depart-before HH:MM   最晚出发（默认 23:59）
  --arrive-after HH:MM    最早到达
  --arrive-before HH:MM   最晚到达
  --same-day              只保留出发当天到达（配合 --arrive-before）
  --next-day              只保留次日到达（配合 --arrive-before）
  --any-time              出发时间不限
  --max-transfers N       最多中转次数（0–3，默认 3）
  --min-transfer N        最小换乘分钟（默认 15）
  --top N                 最多返回方案数（默认 50）
  --types G,D             车型；all 表示不限（默认 ${DEFAULT_TYPES}）
  --ban "G1-99 K"         禁用车次或区间
  --transfer-station 站名 只允许在这些站换乘，可逗号分隔
  --must-pass 站名        必须经过这些站，可逗号分隔
  --same-city             出发站包含同城站
  --exclude-no-hard-seat  排除全列无硬座
  --exclude-soft-sleeper  排除全软卧

搜索模式：
  --mode normal|multi|split   默认 normal
  --slack N                   紧凑换乘可少等分钟（默认 0）
  --profile desktop|mobile    多换乘束宽与时间预算，默认 desktop
  --overnight                 多换乘允许隔夜衔接（默认关；单次等待上限 12 小时、总时长 48 小时）

日期与联网：
  --date YYYY-MM-DD       乘车日期，默认今天；按该日期加载时刻表快照
  --dates D1,D2,...       一次比较多个乘车日；结果按日期分组
  --verify                联网核验 12306 停运车（默认开启）
  --no-verify             跳过 12306 核验，只用离线快照
  --sync                  查询前按需刷新该日期窗口的本地快照
  --sync-budget N         单次最多刷新几个服务日（默认 4，0–16）

输出：
  --json                  结构化 JSON
  --data-dir <目录>       指定时刻表目录
  --verbose               数据目录、耗时等调试信息（写 stderr）
`);
    return;
  }
  if (topic === 'stations') {
    process.stdout.write(`用法：yizhuan stations [关键字] [--limit N]

按关键字搜索站名；不传关键字时列出前 N 个站，默认 30。
`);
    return;
  }
  if (topic === 'info') {
    process.stdout.write('用法：yizhuan info\n\n显示数据目录、版本、开行日期、车站与车次数量。\n');
    return;
  }
  if (topic === 'stops') {
    process.stdout.write('用法：yizhuan stops <车次>\n\n显示某车次的全部停靠站、时刻与站台。\n');
    return;
  }
  if (topic === 'hubs') {
    process.stdout.write(`用法：yizhuan hubs <出发站> <目的站> [选项]

列出两端共同直达的中转枢纽，按前段与后段车程之和排序。
只统计直达车次，不校验接续时间；用于无解时判断“绕哪个枢纽可能可行”。

  --types G,D       车型；all 表示不限
  --same-city       出发站包含同城站
  --limit N         最多返回枢纽数（默认 10）
  --json            结构化 JSON
`);
    return;
  }
  if (topic === 'update') {
    process.stdout.write(`用法：yizhuan update [选项]

默认 dry-run：在临时目录跑更新并报告差异，不写目标目录。

  --apply               真正写入（写入前快照，失败自动回滚）
  --dry-run             显式 dry-run（默认）
  --date YYYY-MM-DD     开行日期，默认今天
  --no-temp             不向 12306 补录临客（更快）
  --with-temp           补录临客（默认）
  --no-new-stations     不自动新建车站
  --cache-dir <目录>    路路通离线包缓存，默认 ~/.cache/yizhuan/lulutong
  --db <文件>           快照数据库，默认 <数据目录>/snapshots.db；种子目录改用本机 state
  --data-dir <目录>     数据目录；默认本机 state，不默认写仓库种子
  --json                最终结果输出 JSON，进度写 stderr
`);
    return;
  }
  if (topic === 'data-check') {
    process.stdout.write(`用法：yizhuan data-check [选项]

校验时刻表、站名、经纬度、站台和清单的格式与版本一致性。
默认只读；缺少数据清单时给出警告，不视为失败。

  --write-manifest   按当前数据生成或覆盖数据清单.json
  --strict           警告也按失败处理（适合 CI / 发布前）
  --data-dir <目录>  数据目录
  --json             结构化 JSON
`);
    return;
  }
  if (topic === 'snapshots') {
    process.stdout.write(`用法：
  yizhuan snapshots list [选项]
  yizhuan snapshots sync --date YYYY-MM-DD [选项]
  yizhuan snapshots prewarm [选项]
  yizhuan snapshots status --date YYYY-MM-DD --station <站名> [选项]
  yizhuan snapshots identity --date YYYY-MM-DD [选项]
  yizhuan snapshots prune [选项]
  yizhuan snapshots station <站名> --from YYYY-MM-DD --to YYYY-MM-DD [选项]
  yizhuan snapshots discovery-stats [--from YYYY-MM-DD] [--to YYYY-MM-DD] [选项]
  yizhuan snapshots train <车次> --date YYYY-MM-DD [选项]

日期快照按服务日（始发日）存放在单个 SQLite 数据库，不再生成按日 txt。
list 只盘点快照与账本，不联网；sync 按乘车日窗口做有限刷新；
prewarm 是单次空闲预建，适合交给 cron / systemd timer 定期执行；
status 主动核验某站某日发车的 12306 开行状态，结果写入逐车状态表；
identity 为已核验车次补 12306 train_no，并刷新站名电报码；
prune 删除保留窗口之外的快照与账本行。
sync / prewarm / status 的 --force 忽略 TTL 和缓存（sync 还忽略失败退避），
强制重抓 / 重核；仍受 --budget 限制，且不会抢占正在执行的任务。
整日时刻表来自路路通，12306 仍用于
单趟、状态和在线增强；status 只核验站级发车，不补整日时刻表。
station 按站查询日期区间内的发车，首次访问旧快照会自动补建索引。
discovery-stats 汇总按查询补全的尝试、写入、未变、跳过原因、失败与重查效果。
train 只同步一趟车的停站，写入按车次覆盖，不重抓整天。
list / station / discovery-stats 可读仓库种子；sync / prewarm / status /
identity / prune / train 会写库，默认只写本机 state，不写仓库种子。

  --date YYYY-MM-DD     日期（sync 为乘车日；status / identity / train 为服务日；prewarm 默认今天）
  --days N              乘车日后最多再看几天到达（sync 默认 1；prewarm 默认 6）
  --budget N            刷新服务日预算（sync 默认 4；prewarm 默认 2；status 默认 24，0 只盘点）；identity 为前缀预算（默认 8）
  --ttl N               账本新鲜期分钟数（sync 默认 10；prewarm 默认 360）
  --force               sync / prewarm / status 忽略 TTL 与缓存；仍受 --budget 限制
  --keep-past N         预建 / 清理保留过去几天（默认 3）
  --keep-future N       额外限制保留未来几天（默认不清理未来）
  --keep-min N          无论如何至少保留最新几份快照（默认 1）
  --from YYYY-MM-DD     station 查询起始服务日（默认今天-2）
  --to YYYY-MM-DD       station 查询结束服务日（默认今天+7）
  --station <站名>      status 核验该站发车；discovery-stats 只看出入该站的记录
  --train-no <编号>     train 使用的 12306 内部车次号；省略时查身份表
  --with-temp           同步时向 12306 补录临客（默认关闭）
  --cache-dir <目录>    路路通离线包缓存
  --db <文件>           快照与账本共用的 SQLite，默认 <数据目录>/snapshots.db；种子目录改用本机 state
  --data-dir <目录>     数据目录；写操作默认本机 state，不默认写仓库种子
  --json                结构化 JSON
`);
    return;
  }
  if (topic === 'online') {
    process.stdout.write(`用法：yizhuan online <车次> --from <站> --to <站> [选项]

通过本机 yizhuan 服务端查询只读在线增强；浏览器与 CLI 都不直连 12306。
上游失败、超时或改版时返回“不可用”，不影响离线搜索。

  --date YYYY-MM-DD   乘车日期，默认今天
  --from <站名>       该段出发站，例如 北京南
  --to <站名>         该段到达站，例如 上海虹桥
  --seat-change       查同车分段（车内换座）方案
  --api-base <URL>    服务端 API，默认 http://127.0.0.1:8766/api
  --json              结构化 JSON
`);
    return;
  }
  if (topic === 'provenance') {
    process.stdout.write(`用法：yizhuan provenance [选项]

盘点同城接驳、手动补站、站台与站点文件的来源、优先级、核验时间和数据版本。
来源记录写入 snapshots.db 的 derived_provenance 表；内容未变时不会重复刷新。

  --kind <类型>       city-link / city-link-source / manual-stop / platform / station
  --source <来源>     按来源字符串过滤
  --key <键>          按记录键过滤，例如 北京南|北京
  --limit N           明细最多显示多少条（默认 50）
  --all               显示全部明细
  --db <文件>         快照数据库，默认 <数据目录>/snapshots.db
  --json              结构化 JSON
`);
    return;
  }
  process.stdout.write(`驿转 CLI ${VERSION}

用法：
  yizhuan <命令> [参数]
  bun run cli <命令> [参数]

命令：
  search <出发站> <目的站>   查询中转方案
  hubs <出发站> <目的站>     无解时的中转枢纽推荐
  stations [关键字]          搜索站名
  info                       查看数据版本与规模
  stops <车次>               查看车次停靠站
  online <车次>              查该段 12306 余票、票价与正晚点
  update                     更新时刻表（默认 dry-run）
  snapshots                  盘点 / 同步 / 预建 / 补身份 / 清理日期快照
  provenance                 盘点派生数据来源、优先级与版本
  data-check                 校验数据文件与清单

全局选项：
  --data-dir <目录>   指定时刻表数据目录
  --json              结构化 JSON 输出
  --verbose           调试信息写 stderr
  -h, --help          显示帮助；可写 help search
  -V, --version       显示版本

示例：
  yizhuan search 北京 上海 --depart 07:00 --arrive-before 22:00
  yizhuan search 北京南 杭州东 --mode multi --json
  yizhuan search 深圳 乌鲁木齐 --dates 2026-12-07,2026-12-08,2026-12-09
  yizhuan hubs 北京 上海 --limit 15
  yizhuan stations 北京 --limit 20
  yizhuan info
  yizhuan snapshots sync --date 2026-12-05 --days 1
  yizhuan snapshots sync --date 2026-12-05 --force --budget 4
  yizhuan snapshots prewarm --days 6 --budget 2
  yizhuan snapshots status --date 2026-12-07 --station 北京南 --budget 24
  yizhuan snapshots identity --date 2026-12-07 --budget 8
  yizhuan snapshots prune --keep-past 3 --keep-future 10
  yizhuan snapshots station 深圳 --from 2026-12-07 --to 2026-12-09
  yizhuan snapshots discovery-stats --from 2026-12-01 --to 2026-12-31
  yizhuan snapshots train G1 --date 2026-12-07
  yizhuan provenance --kind manual-stop --all
  yizhuan online G1 --from 北京南 --to 上海虹桥 --date 2026-12-05
  yizhuan data-check --data-dir data/base
`);
}
