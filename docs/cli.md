# CLI 输出与错误契约

`yizhuan` 的调用方优先是 agent，其次才是人。脚本和 agent 应只看退出码与
JSON 里的 `code`，不要解析 `message` 文案。

## JSON 模式

查询、数据与快照命令都支持 `--json`；`snapshots render` 输出时刻表正文，
是唯一的例外。也可以设置环境变量 `YIZHUAN_JSON=1`，整次调用都按 JSON
输出，不必逐条命令加参数。环境变量适合包装脚本和 agent。

```bash
yizhuan info --json
YIZHUAN_JSON=1 yizhuan search 北京南 上海虹桥
```

参数解析失败发生在 `--json` 生效之前，所以需要“参数错误也用 JSON”的调用方
应设置 `YIZHUAN_JSON=1`。不要把值为 `--json` 的普通参数误当成开关；是否需要
JSON 由 clap 解析结果和 `YIZHUAN_JSON` 决定。

## 命令输出形状

当前版本不同命令的 JSON 外壳并不完全一致，调用方应按命令读取：

- `search`：对象，方案在 `plans[]`，方案字段用 camelCase（如
  `durationMinutes`、`transfers`、`highSpeedLegs`）。
- `direct`：方案数组，每个元素就是一条方案，不再包 `plans`；字段用 snake_case
  （如 `duration_minutes`、`transfer_count`、`legs`）。
- `multi`、`split`：对象，方案在 `plans[]`，方案字段用 snake_case。
- `api check`：巡检报告对象，`checks[]` 逐接口给出状态、问题与耗时；
  只有基线读写或参数错误才走下面的错误 JSON。
- `snapshots render`：输出时刻表正文，不是 JSON。

不要用一个通用解析器假设所有命令同构。字段命名若在后续版本统一，会按早期阶段
策略更新本文和对应测试。

## 退出码

| 退出码 | 含义 |
| --- | --- |
| `0` | 成功 |
| `1` | 命令运行失败 |
| `2` | 参数解析失败 |
| `130` | 用户中断（`update` 写入过程中） |

`api check` 的退出码同样是 `0` 成功、`1` 发现漂移或运行错误、`2` 参数错误；
但发现漂移时 stdout 仍是完整巡检报告，不是错误 JSON。调用方应先读退出码，
再读报告里的 `ok` 与 `summary`。

## 错误 JSON

参数解析失败和运行失败都返回同一结构：

```json
{
  "ok": false,
  "code": "invalid_args",
  "message": "缺少必需参数",
  "usage": "Usage: yizhuan search <出发站> <目的站> [选项]"
}
```

- `ok`：失败时固定为 `false`。
- `code`：稳定错误码，见下表。
- `message`：中文说明，面向 agent 和用户。
- `usage`：只在参数解析失败时出现，保留 clap 原文，不做翻译。

当前错误码：

| `code` | 退出码 | 场景 |
| --- | --- | --- |
| `invalid_args` | `2` | 缺少参数、参数冲突、取值不合法 |
| `command_failed` | `1` | 数据缺失、网络或磁盘等运行期失败 |

错误码只增不改；新增运行期错误时补新 `code`，不要复用 `command_failed` 的
含义。

## 非 JSON 模式

失败信息写到 stderr，格式为 `错误：<message>`；参数解析失败时随后再输出
clap 的原始 `usage`。stdout 只放正常结果。
