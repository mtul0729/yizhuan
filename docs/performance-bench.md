# 核心搜索性能基准

`crates/train-bench` 是离线基准程序，只测 `train-core` 的候选集合搜索
（多起点 × 多终点）。它不启动 HTTP 服务，不访问 12306，不读取日期快照或
用户设置，也不生成结果文本。目的是在固定数据和固定场景下观察：

- 并行搜索的墙钟耗时分布（中位数、P95、标准差）
- 同一场景串行执行的墙钟耗时，以及每个起点自己的耗时和产出
- 搜索的 `expand`（逐轮展开、同城松弛与剪枝）和 `assemble`（拼装、过滤、
  去重与排序）分阶段耗时
- 串行与并行的结果指纹是否一致
- 搜索期间进程堆分配峰值

## 运行

在 `code/` 下执行：

```bash
nix develop --command cargo run --release -p train-bench -- \
  --case S1 --case S7 --case S9 \
  --repeat 3 --warmup 1 --serial-trace \
  --json /tmp/yizhuan-bench.json
```

默认读取 `data/base` 和 `docs/scenarios/rail-travel-scenarios.json`，只取
`normal` 模式。常用参数：

| 参数 | 说明 |
| --- | --- |
| `--case <ID>` | 选择场景，可重复；默认 `S1`、`S7`、`S9` |
| `--repeat <N>` | 正式采样次数，至少 1 |
| `--warmup <N>` | 正式采样前的预热次数 |
| `--serial-trace` | 额外跑一遍串行，输出逐起点耗时和串并行加速比 |
| `--json <PATH>` | 写入机器可读报告 |
| `--baseline <PATH>` | 与旧 JSON 报告比较中位数，并检查 schema 版本 |
| `--date`、`--db`、`--cache-dir` | 覆盖数据日期、快照库和城市索引缓存 |

`--date` 未指定时使用种子时刻表；指定日期但快照不可用时会回退到种子数据并
在 stderr 提示。基准数据不要求是最新图定时刻，只要足够典型、可重复即可。

堆分配统计由默认开启的 `alloc-stats` feature 提供。若怀疑计数分配器的原子
竞争影响耗时，可用 `--no-default-features` 关闭：报告里的堆峰值显示为 `-`，
本机实测耗时差异约 2% 以内。正式基线应固定使用同一种构建方式。

## 读报告

- `parallel`：`--repeat` 次并行执行的中位墙钟。
- `serial`：整轮串行执行的墙钟；下面的 `serial-sum` 是各起点耗时之和，
  与串行墙钟接近说明计时开销很小。
- `phases`：分阶段耗时，`expand` 覆盖逐轮车次扫描、标签生成、同城松弛和
  剪枝，`assemble` 只覆盖从终点标签拼装方案、过滤、去重和排序。JSON 中对应
  `expandMs` / `assembleMs`。并行运行的阶段耗时是各起点之和，不是墙钟；
  只有串行运行的 `expand + assemble` 可以直接与 `wallMs` 对比。
- `speedup`：`serial / parallel`，只反映本次运行，不是理论上限。
- `peak-heap`：搜索调用期间进程堆分配峰值，由基准自带的计数 allocator
  统计，**不是 RSS**，也不含线程栈、映射文件和分配器保留的空闲页。
- `origins` / `candidates` / `journeys`：逐起点的候选条数和方案数。
- `result`：`stats` 与所有方案签名的 FNV-1a 指纹；串行和并行不一致时
  程序直接失败。

报告头记录操作系统、架构、逻辑 CPU、工作线程上限和 `release` / `debug`
构建类型。不同机器、不同数据、不同构建类型的结果不能直接比较；正式基线
必须使用相同数据、相同构建和相同机器，并先预热。

## 边界

基准场景和耗时都不代表线上请求延迟：线上还包含快照同步、12306 核验、
缓存和序列化。需要评估端到端表现时，应另用服务端日志或压测工具，不要把
这里的数字外推成产品延迟。
