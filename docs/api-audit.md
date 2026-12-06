# 上游 API 巡检

`yizhuan api check` 用真实网络请求巡检本项目依赖的上游接口。它复用生产解析器，
既确认样本还能解出业务字段，也比较 JSON 的字段路径与类型，尽早发现 12306 或
路路通改版。

巡检是维护入口，不是用户查询链路；普通搜索和 Web 服务不会自动运行它。

## 覆盖范围

| 检查 id | 上游 |
| --- | --- |
| `station_names` | 12306 站名表 |
| `left_ticket_init` | 余票初始化页与会话 Cookie |
| `left_ticket_query` | 余票查询、字段串与当前查询路径 |
| `ticket_price` | 票价与席别 |
| `punctuality` | 正晚点 |
| `station_board` | 车站大屏 |
| `train_diagram` | 车次开行状态 |
| `train_stops` | 单趟停站 |
| `train_identity` | 车次稳定身份 |
| `lulutong_version` | 路路通版本文件与数据地址 |
| `account_login_qr` | 账号二维码创建；默认跳过，需 `--include-account` |
| `account_authenticated` | 登录后接口；巡检不读取会话，固定报告跳过 |

余票查询会先取一趟样本；未指定 `--train` 时使用结果中的第一趟。依赖样本的
开行状态、停站和车次身份检查在当天没有该车次时报告 `skipped`，不误判为契约
漂移。

公开构建不内置路路通来源地址。`lulutong_version` 只有部署者设置
`YIZHUAN_LULUTONG_VERSION_URL` 时才会运行；未设置时报告 `skipped`，不会联网。

## 报告状态

| 状态 | 含义 |
| --- | --- |
| `ok` | 请求成功，解析通过，字段与基线一致 |
| `changed` | 出现新增字段或查询路径切换；默认只提示，`--strict` 时失败 |
| `drift` | 基线字段缺失、类型变化、解析失败或语义异常 |
| `error` | 网络、超时或 HTTP 错误 |
| `skipped` | 前置条件不足、当天无样本、账号接口未启用等 |

报告只包含接口 id、字段路径、类型、计数和错误说明。不会写入响应正文、Cookie、
订单、乘客或票据；账号会话也不会被读取。

## 命令

```bash
yizhuan api check
yizhuan api check --json
yizhuan api check --date 2026-12-12 --train G531 --from 北京南 --to 上海虹桥
yizhuan api check --include-account
yizhuan api check --strict
```

常用参数：

- `--date YYYY-MM-DD`：样本乘车日；默认五天后。
- `--train <车次>`：指定余票样本车次；默认取第一趟。
- `--from`、`--to`：样本站对；默认北京南到上海虹桥。
- `--timeout-ms`：单次请求超时，默认 12000 毫秒。
- `--json`：输出结构化报告。
- `--strict`：把 `changed` 也视为失败。
- `--include-account`：只检查二维码创建，不轮询、不读取账号会话。

发现 `drift` 或 `error` 时退出码为 `1`；参数或基线文件错误为 `2`。

## 字段基线

基线位于 `crates/train-host/api-baseline.json`，只保存检查 id、JSON 路径和类型。
数组元素折叠成 `[]`，例如 `$.data.result[]`；`null` 不会打破已有的标量类型。

日常巡检读取内嵌基线，不需要额外参数。上游确认新增字段或修改响应后，维护者显式
生成新基线并审查 diff：

```bash
yizhuan api check \
  --baseline crates/train-host/api-baseline.json \
  --update-baseline
```

更新规则：

- 只有 `ok`，或仅由新增字段导致的 `changed`，才会写回该接口。
- 字段缺失、改型、解析失败、语义异常、路径切换和跳过都不会覆盖旧基线。
- 命令不会自动提交、推送或修改内嵌基线；必须人工检查后随代码提交。

`--update-baseline` 必须同时指定 `--baseline`，避免无意覆盖仓库内嵌基线。

## 定期巡检

`.github/workflows/api-audit.yml` 每周一凌晨（北京时间）运行一次
`yizhuan api check --json`，也支持手动触发。JSON 报告作为 workflow artifact
保存；发现漂移、错误或命令失败时 workflow 失败。它不会自动更新基线或提交代码。

排查顺序：

1. 先看失败接口的 `status`、`issues[].kind` 与 `path`。
2. 用相同日期和车次手动运行 `yizhuan api check --json`，排除当天无样本。
3. 对照上游响应修改解析器或接口常量，并补回归测试。
4. 确认契约变化后，再显式更新基线并审查 diff。
