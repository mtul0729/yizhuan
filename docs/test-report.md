# 测试报告

> 此文件由 `bun run test:report` 自动生成，请勿手工修改。

## 结论

**通过**：376 个用例，0 失败，0 跳过，63907 次断言。

| 项目 | 结果 |
| --- | --- |
| 执行时间 | 2026-12-02 13:29:13（Asia/Shanghai） |
| 分支 / 提交 | `main` / `8743827` |
| 工作区 | 有未提交改动 |
| 运行环境 | linux x64 / 7.3.6，Bun 1.4.4 |
| 测试结果 | 376 通过 / 0 失败 / 0 跳过 |
| 断言次数 | 63907 |
| 测试耗时 | 54.28 s |
| 类型检查 | 通过（6.90 s） |
| 数据版本 | 20261127 |
| 开行日期 | 2026/11/26 |

## 测试范围

本轮包含核心测试 267 个、CLI 测试 50 个、Web 测试 52 个。真实查询用例使用仓库内 `data/base` 的时刻表数据。

浏览器冒烟测试（`smoke:web`、`smoke:persist`、`smoke:pwa`、`smoke:mobile`）需要 Chromium 和正在运行的服务，不在本命令范围内。

## 分模块结果

| 测试文件 | 覆盖内容 | 用例 | 断言 | 耗时 | 结果 |
| --- | --- | ---: | ---: | ---: | --- |
| `packages/core/test/regionPriority.test.ts` | 区域重点站识别与排序 | 7 | 209 | 5.3 ms | 通过 |
| `packages/core/test/updateSafety.test.ts` | 更新校验、坏包保护和备份上限 | 8 | 35 | 191 ms | 通过 |
| `packages/core/test/userRoutePriority.test.ts` | 用户常用站配对、提取与排序 | 12 | 40 | 4.5 ms | 通过 |
| `packages/core/test/arrivalFilter.test.ts` | 到达时间窗、次日与最晚到达过滤 | 5 | 101 | 5.87 s | 通过 |
| `packages/core/test/dataFiles.test.ts` | — | 4 | 28 | 2.3 ms | 通过 |
| `packages/core/test/departureFilter.test.ts` | — | 2 | 130 | 10.51 s | 通过 |
| `packages/core/test/hubRecommend.test.ts` | — | 3 | 169 | 1.07 s | 通过 |
| `packages/core/test/journeyView.test.ts` | — | 3 | 24 | 1.5 ms | 通过 |
| `packages/core/test/multiTransfer.test.ts` | 多换乘次数上限与结果返回 | 3 | 20 | 2.29 s | 通过 |
| `packages/core/test/sameCity.test.ts` | 同城站关系、坐标有效性与换乘时间 | 7 | 6179 | 1.09 s | 通过 |
| `packages/core/test/searchEngine.test.ts` | — | 1 | 7 | 602 ms | 通过 |
| `packages/core/test/searchRequest.test.ts` | — | 15 | 42 | 3.2 ms | 通过 |
| `packages/core/test/unit.test.ts` | 文本时间、屏蔽席别、补站、数据加载与设置 | 13 | 77 | 584 ms | 通过 |
| `packages/core/test/journeyConstraints.test.ts` | 三种模式的行程级约束与到达日上限 | 8 | 134 | 8.40 s | 通过 |
| `packages/core/test/multiSameCity.test.ts` | 多换乘同城接驳、回头路与到达窗剪枝 | 7 | 30 | 13 ms | 通过 |
| `packages/core/test/stationIndex.test.ts` | 站级发车索引的结构与查询等价性 | 3 | 55528 | 2.79 s | 通过 |
| `packages/core/test/snapshotDate.test.ts` | — | 1 | 5 | 269 ms | 通过 |
| `packages/core/test/snapshotSync.test.ts` | — | 9 | 37 | 927 ms | 通过 |
| `packages/core/test/snapshotPrewarm.test.ts` | — | 6 | 19 | 767 ms | 通过 |
| `packages/core/test/snapshotStore.test.ts` | — | 6 | 24 | 604 ms | 通过 |
| `packages/core/test/datedWindow.test.ts` | — | 9 | 32 | 943 ms | 通过 |
| `packages/core/test/serviceStatusStore.test.ts` | — | 6 | 21 | 634 ms | 通过 |
| `packages/core/test/serviceCalendarCache.test.ts` | — | 5 | 30 | 87 ms | 通过 |
| `packages/core/test/snapshotsMigration.test.ts` | — | 2 | 25 | 348 ms | 通过 |
| `packages/core/test/identityStore.test.ts` | — | 7 | 27 | 621 ms | 通过 |
| `packages/core/test/trainIdentityFetch.test.ts` | — | 2 | 4 | 2.5 ms | 通过 |
| `packages/core/test/cancelledTrains.test.ts` | — | 5 | 17 | 292 ms | 通过 |
| `packages/core/test/stationDepartureStore.test.ts` | — | 4 | 12 | 398 ms | 通过 |
| `packages/core/test/snapshotIdentity.test.ts` | — | 3 | 11 | 2.7 ms | 通过 |
| `packages/core/test/snapshotCommit.test.ts` | — | 3 | 19 | 295 ms | 通过 |
| `packages/core/test/overnightTransfer.test.ts` | — | 3 | 14 | 5.4 ms | 通过 |
| `packages/core/test/upstreamCache.test.ts` | — | 3 | 10 | 273 ms | 通过 |
| `packages/core/test/trainOverride.test.ts` | — | 7 | 17 | 2.8 ms | 通过 |
| `packages/core/test/trainOverrideStore.test.ts` | — | 4 | 12 | 473 ms | 通过 |
| `packages/core/test/trainSync.test.ts` | — | 6 | 16 | 544 ms | 通过 |
| `packages/core/test/trainDiscovery.test.ts` | — | 23 | 72 | 1.72 s | 通过 |
| `packages/core/test/plannerCacheStore.test.ts` | — | 6 | 19 | 457 ms | 通过 |
| `packages/core/test/plannerFrontier.test.ts` | — | 4 | 13 | 1.6 ms | 通过 |
| `packages/core/test/discoveryStatsStore.test.ts` | — | 4 | 13 | 252 ms | 通过 |
| `packages/core/test/provenance.test.ts` | — | 2 | 15 | 85 ms | 通过 |
| `packages/core/test/plannerCache.test.ts` | — | 16 | 46 | 5.7 ms | 通过 |
| `packages/core/test/plannerProfile.test.ts` | 性能档位的每站标签上限 | 3 | 13 | 1.7 ms | 通过 |
| `packages/core/test/queryIsolation.test.ts` | 跨目的地复用、调用方选项只读与并发紧凑标记 | 4 | 5 | 1.52 s | 通过 |
| `packages/core/test/searchRun.test.ts` | — | 9 | 31 | 5.1 ms | 通过 |
| `packages/core/test/snapshotWorkspace.test.ts` | — | 2 | 10 | 178 ms | 通过 |
| `packages/core/test/searchDebt.test.ts` | — | 2 | 5 | 9.6 ms | 通过 |
| `packages/ui-web/test/build.test.ts` | 生产构建、清单校验与失败保护 | 3 | 10 | 16 ms | 通过 |
| `packages/ui-web/test/searchRequest.test.ts` | 页面状态到查询请求的转换 | 5 | 14 | 1.1 ms | 通过 |
| `packages/ui-web/test/onlineEnhancement.test.ts` | 余票 / 票价 / 批量查询 / 正晚点解析、降级与限流 | 24 | 118 | 516 ms | 通过 |
| `packages/ui-web/test/onlineContract.test.ts` | 12306 样本契约比较与离线回放 | 4 | 14 | 4.6 ms | 通过 |
| `packages/ui-web/test/onlineSummary.test.ts` | — | 7 | 26 | 2.3 ms | 通过 |
| `packages/ui-web/test/searchProfile.test.ts` | — | 3 | 3 | 0.757 ms | 通过 |
| `packages/ui-web/test/stateDefaults.test.ts` | — | 1 | 2 | 0.212 ms | 通过 |
| `packages/ui-web/test/seatChange.test.ts` | — | 5 | 13 | 0.659 ms | 通过 |
| `packages/cli/test/args.test.ts` | CLI 参数解析、校验和错误处理 | 8 | 16 | 1.7 ms | 通过 |
| `packages/cli/test/search.test.ts` | CLI search/info/stops 与 JSON 输出 | 8 | 34 | 2.26 s | 通过 |
| `packages/cli/test/update.test.ts` | 更新日期解析与校验 | 4 | 9 | 2.0 ms | 通过 |
| `packages/cli/test/dataCheck.test.ts` | data-check 缺失、严格、生成和篡改场景 | 4 | 16 | 596 ms | 通过 |
| `packages/cli/test/searchMatrix.test.ts` | 真实数据上的查询筛选矩阵 | 6 | 155 | 3.93 s | 通过 |
| `packages/cli/test/testReport.test.ts` | 测试报告解析、渲染和文件写入 | 5 | 25 | 4.6 ms | 通过 |
| `packages/cli/test/snapshots.test.ts` | — | 13 | 70 | 1.53 s | 通过 |
| `packages/cli/test/provenance.test.ts` | — | 2 | 14 | 265 ms | 通过 |
| `packages/data-manifest/test/manifest.test.ts` | 数据清单生成、原子写入、SHA-256 校验与构建期兜底 | 7 | 21 | 3.4 ms | 通过 |
| **合计** | | **376** | **63907** | **54.28 s** | **通过** |

## 测试明细

### `packages/core/test/regionPriority.test.ts`

覆盖：区域重点站识别与排序。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| isRegionPriorityStation > 识别京津冀与东北重点车站 | 8 | 0.079 ms | 通过 |
| isRegionPriorityStation > 不误判其他地区车站（含江苏滨海各站） | 10 | 0.122 ms | 通过 |
| isRegionPriorityStation > 覆盖重点区域前缀且忽略首尾空白 | 180 | 0.359 ms | 通过 |
| isRegionPriorityStation > 匹配多个前缀的车站只计一次（谓词为布尔值） | 3 | 0.020 ms | 通过 |
| orderStationsByRegion > 重点区域车站排在前，组内保持原频率顺序 | 1 | 0.139 ms | 通过 |
| orderStationsByRegion > 总数不超过 200，且截断后仍是重点区域优先 | 5 | 1.4 ms | 通过 |
| orderStationsByRegion > 支持自定义更小的上限与空输入 | 2 | 0.040 ms | 通过 |

### `packages/core/test/updateSafety.test.ts`

覆盖：更新校验、坏包保护和备份上限。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 一键更新安全规则 > 远端版本不更新时不下载、不覆盖；0 车次放弃写入 | 4 | 6.5 ms | 通过 |
| 一键更新安全规则 > 匹配车次不足现有 1/3 时取消写入 | 3 | 1.9 ms | 通过 |
| 一键更新安全规则 > 坏包解压失败时保留旧数据 | 3 | 1.2 ms | 通过 |
| 一键更新安全规则 > 接受路路通新版 t.i / s.i / t.rule 文件名并正常写入 | 7 | 2.7 ms | 通过 |
| 一键更新安全规则 > snapshot 模式只写日期快照，不改主表 | 8 | 83 ms | 通过 |
| 一键更新安全规则 > snapshot 模式没有快照仓库时明确失败，不回退写文件 | 4 | 1.0 ms | 通过 |
| 一键更新安全规则 > all 模式同时写主表与日期快照 | 5 | 84 ms | 通过 |
| 一键更新安全规则 > 备份目录最多保留 5 份 | 1 | 0.892 ms | 通过 |

### `packages/core/test/userRoutePriority.test.ts`

覆盖：用户常用站配对、提取与排序。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| buildUserPairs > 当前输入 + 历史按索引配对，并过滤空项与重复项 | 1 | 0.221 ms | 通过 |
| buildUserPairs > 最多 16 对，且忽略只有一侧的当前输入 | 2 | 0.103 ms | 通过 |
| collectUserStations > 直达车次提取起终点及区间内沿途站 | 6 | 0.511 ms | 通过 |
| collectUserStations > 无直达时按频次选两侧共有的中转站（最多 8 个） | 6 | 0.183 ms | 通过 |
| collectUserStations > 真实地点对 石家庄→北京朝阳 能提取沿途站 | 5 | 0.083 ms | 通过 |
| collectUserStations > 总数不超过 60，忽略空站名与空白输入 | 4 | 0.623 ms | 通过 |
| orderStationsByUserFirst > 用户相关站、区域站、其余站三段有序，组内保持频率顺序 | 1 | 0.134 ms | 通过 |
| orderStationsByUserFirst > 用户站即使属于重点区域也只计入第一段，且总数受上限约束 | 4 | 0.844 ms | 通过 |
| orderStationsByUserFirst > 空集合与空列表保持原有区域排序逻辑 | 2 | 0.038 ms | 通过 |
| mergeMissingUserStations > 表外用户站补到列表头部，并在三段排序中位于频率榜用户站之前 | 4 | 0.110 ms | 通过 |
| mergeMissingUserStations > 差集为空时输出与输入一致，且不重复补入 | 2 | 0.055 ms | 通过 |
| mergeMissingUserStations > 补入表外站后总数仍受 200 上限约束 | 3 | 0.513 ms | 通过 |

### `packages/core/test/arrivalFilter.test.ts`

覆盖：到达时间窗、次日与最晚到达过滤。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 到达时间上限筛选 > 三种模式都按到达钟点过滤（22:00 前，高铁线路） | 53 | 3.90 s | 通过 |
| 到达时间上限筛选 > 隔天凌晨到达按次日钟点保留，不当成当天超时 | 4 | 337 ms | 通过 |
| 到达时间上限筛选 > 不设置上限时保持全部到达时间（默认 23:59） | 2 | 475 ms | 通过 |
| 到达时间上限筛选 > 勾选次日：只保留次日到达的方案，当天到达被排除 | 29 | 588 ms | 通过 |
| 到达时间上限筛选 > 最晚到达仅限出发当天或次日，第 3 天及以后到达被排除 | 13 | 561 ms | 通过 |

### `packages/core/test/dataFiles.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 数据文件清单 > 文件名唯一，清单覆盖全部角色 | 15 | 0.109 ms | 通过 |
| 数据文件清单 > 更新必需文件等于生成文件加清单自身 | 1 | 0.026 ms | 通过 |
| 数据文件清单 > 用户可编辑文件与更新生成文件都随构建发布 | 7 | 0.036 ms | 通过 |
| 数据文件清单 > 生成文件在基础数据目录中齐全 | 5 | 0.071 ms | 通过 |

### `packages/core/test/departureFilter.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 出发时间窗筛选 > 窄窗内三种模式结果都不越界，且非空窗不被误杀 | 127 | 7.10 s | 通过 |
| 出发时间窗筛选 > 出发时间不限时保留全部方案 | 3 | 3.40 s | 通过 |

### `packages/core/test/hubRecommend.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 中转枢纽推荐 > 北京南 → 上海虹桥：给出两端直达的枢纽并按车程排序 | 164 | 351 ms | 通过 |
| 中转枢纽推荐 > limit 生效，且不把起终点的同城站当作枢纽 | 3 | 359 ms | 通过 |
| 中转枢纽推荐 > 车站不存在或起终点相同返回空列表 | 2 | 357 ms | 通过 |

### `packages/core/test/journeyView.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 行程展示 DTO > 一次推导摘要、等待、车次、站台、同城接驳与到达行 | 12 | 0.897 ms | 通过 |
| 行程展示 DTO > 文本适配器与旧 JourneyFormatter 输出一致，并带紧凑换乘事实 | 7 | 0.192 ms | 通过 |
| 行程展示 DTO > 逐行文本只消费 DTO 字段 | 5 | 0.047 ms | 通过 |

### `packages/core/test/multiTransfer.test.ts`

覆盖：多换乘次数上限与结果返回。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 多换乘换乘次数下限 > buildMultiOptions 的 minTransfers 跟随 maxTransfers 而非固定 3 | 5 | 0.109 ms | 通过 |
| 多换乘换乘次数下限 > 最多中转 2 次 + 多换乘模式能返回方案（回归硬编码 3 导致的 0 条） | 11 | 1.66 s | 通过 |
| 多换乘换乘次数下限 > 固定状态预算下重复执行结果一致，并显式标记截断 | 4 | 633 ms | 通过 |

### `packages/core/test/sameCity.test.ts`

覆盖：同城站关系、坐标有效性与换乘时间。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 同城车站换乘时间（完整表） > 占位经纬度与越界坐标被判定为无效 | 4 | 0.048 ms | 通过 |
| 同城车站换乘时间（完整表） > 载入后占位坐标站点没有 hasCoord | 4 | 276 ms | 通过 |
| 同城车站换乘时间（完整表） > 全部合法同城站对均有链接且分钟数合理 | 1258 | 288 ms | 通过 |
| 同城车站换乘时间（完整表） > 30 个已核实换乘时间原样保留 | 120 | 261 ms | 通过 |
| 同城车站换乘时间（完整表） > 12306 表只补本地缺失站对，本地表与人工排除优先 | 9 | 259 ms | 通过 |
| 同城车站换乘时间（完整表） > 显式表为 3 列 Tab 分隔且带 BOM | 2608 | 1.6 ms | 通过 |
| 同城车站换乘时间（完整表） > 12306 表为 5 列 Tab 分隔，分钟数为正整数 | 2176 | 0.971 ms | 通过 |

### `packages/core/test/searchEngine.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 搜索会话独占时刻表 > 初始化与刷新各只加载一次，并同步换代派生对象 | 7 | 581 ms | 通过 |

### `packages/core/test/searchRequest.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 统一搜索请求 > 产品默认值集中在一处 | 5 | 0.483 ms | 通过 |
| 统一搜索请求 > 映射字段：数量与换乘 | 3 | 0.119 ms | 通过 |
| 统一搜索请求 > 映射字段：时间窗与次日 | 5 | 0.123 ms | 通过 |
| 统一搜索请求 > 映射字段：不限出发时间覆盖时间窗 | 3 | 0.077 ms | 通过 |
| 统一搜索请求 > 映射字段：筛选开关 | 5 | 0.071 ms | 通过 |
| 统一搜索请求 > 映射字段：日期、同城与出发时间 | 3 | 0.060 ms | 通过 |
| 统一搜索请求 > 站名后缀归一、去重，并生成换乘说明 | 4 | 0.123 ms | 通过 |
| 统一搜索请求 > 拒绝非法请求：中转次数超过产品上限 | 2 | 0.141 ms | 通过 |
| 统一搜索请求 > 拒绝非法请求：结果数量不是整数 | 2 | 0.016 ms | 通过 |
| 统一搜索请求 > 拒绝非法请求：时间越界 | 2 | 0.024 ms | 通过 |
| 统一搜索请求 > 拒绝非法请求：车型不是单字母 | 2 | 0.018 ms | 通过 |
| 统一搜索请求 > 拒绝非法请求：布尔字段类型错误 | 2 | 0.018 ms | 通过 |
| 统一搜索请求 > 拒绝非法请求：站名列表类型错误 | 2 | 0.027 ms | 通过 |
| 统一搜索请求 > 只允许指定换乘站时，找不到站名直接报错 | 1 | 0.068 ms | 通过 |
| 统一搜索请求 > 必经站找不到时报错 | 1 | 0.059 ms | 通过 |

### `packages/core/test/unit.test.ts`

覆盖：文本时间、屏蔽席别、补站、数据加载与设置。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 时间与文本工具（TextUtil 1:1） > 解析与格式化 | 11 | 0.148 ms | 通过 |
| 时间与文本工具（TextUtil 1:1） > todayLocalIso 返回本地时区当天日期，不因 UTC 偏移到前一天 | 4 | 0.109 ms | 通过 |
| 时间与文本工具（TextUtil 1:1） > 跨天接续 dayK 公式与原版一致 | 3 | 0.022 ms | 通过 |
| 屏蔽规则 > 普通搜索：首字母 + 区间 | 4 | 0.144 ms | 通过 |
| 屏蔽规则 > 多换乘搜索：支持尾缀 | 2 | 0.097 ms | 通过 |
| 席别规则：黑名单 > 白名单 > 前缀 > 按文件解析并正确判定 | 8 | 0.216 ms | 通过 |
| 手动补站 > 解析多种天数写法 | 5 | 0.054 ms | 通过 |
| 手动补站 > V623 博克图次日补站生效且保存不丢用户数据 | 6 | 304 ms | 通过 |
| 真实数据加载统计 > 车次数 / 站数 / 版本与原版一致 | 9 | 277 ms | 通过 |
| 站台二进制解析 > 按 4+9+len 字节布局解析并展开双编号 | 2 | 0.244 ms | 通过 |
| 设置与历史上限 > pushHistory 最多保留 15 条且最新在前 | 4 | 0.069 ms | 通过 |
| 设置与历史上限 > 从 ini 读回布尔与数字值 | 4 | 0.805 ms | 通过 |
| 核心零平台依赖 > 算法与数据层不直接引用 window/wx/electron/fs | 15 | 0.617 ms | 通过 |

### `packages/core/test/journeyConstraints.test.ts`

覆盖：三种模式的行程级约束与到达日上限。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 多换乘的行程约束 > 必经站：结果全部经过指定站 | 21 | 2.37 s | 通过 |
| 多换乘的行程约束 > 限定换乘站：换乘只发生在指定站 | 41 | 404 ms | 通过 |
| 多换乘的行程约束 > 卧铺排除：不返回全卧铺车次 | 16 | 406 ms | 通过 |
| 多换乘的行程约束 > 到达日上限：按用户设置截断跨日方案 | 24 | 380 ms | 通过 |
| 拆段的行程约束 > 卧铺排除：基础方案里的全卧铺被替换或删除 | 5 | 415 ms | 通过 |
| 拆段的行程约束 > 到达日上限：不再固定按 2 天处理 | 7 | 411 ms | 通过 |
| 拆段的行程约束 > 必经站：基础与替换结果都经过指定站 | 13 | 3.48 s | 通过 |
| 拆段的行程约束 > 限定换乘站：替换出的换乘不落到集合外 | 7 | 538 ms | 通过 |

### `packages/core/test/multiSameCity.test.ts`

覆盖：多换乘同城接驳、回头路与到达窗剪枝。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 多换乘的同城接驳 > 起点同城：开启后从同城站上车，关闭后不越界 | 9 | 1.7 ms | 通过 |
| 多换乘的同城接驳 > 中途同城：换乘预留叠加接驳时间，关闭后不走同城边 | 6 | 0.178 ms | 通过 |
| 多换乘的同城接驳 > 回头路剪枝：不把已访问的站再排进方案 | 3 | 0.203 ms | 通过 |
| 多换乘的到达窗剪枝 > 到达钟点越上限的直接截断 | 2 | 0.090 ms | 通过 |
| 多换乘的到达窗剪枝 > 次日勾选：只保留次日且钟点在上限内的方案 | 3 | 0.100 ms | 通过 |
| 多换乘的到达窗剪枝 > 到达日上限按绝对日截断跨日方案 | 2 | 0.093 ms | 通过 |
| 多换乘选项映射 > 到达窗与同城开关从 SearchOptions 透传 | 5 | 0.050 ms | 通过 |

### `packages/core/test/stationIndex.test.ts`

覆盖：站级发车索引的结构与查询等价性。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 站级发车索引 > 按站覆盖全部停站，条目与车次停站一致且按发车时间升序 | 55496 | 289 ms | 通过 |
| 站级发车索引 > 普通模式：索引拉取与全表扫描的方案签名、顺序、统计一致 | 30 | 2.47 s | 通过 |
| 站级发车索引 > buildStationDepartures 不复用缓存，便于独立校验 | 2 | 23 ms | 通过 |

### `packages/core/test/snapshotDate.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 单快照的日期标注 > 查询未来日期时回退当前快照，并同时给出两个日期 | 5 | 267 ms | 通过 |

### `packages/core/test/snapshotSync.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| snapshotWindow > 覆盖乘车日前两天到到达日上限 | 3 | 0.239 ms | 通过 |
| SnapshotSynchronizer > 一次刷新不超过预算，未跑到的日期标记 remaining | 5 | 131 ms | 通过 |
| SnapshotSynchronizer > TTL 内同一窗口不重复刷新 | 4 | 137 ms | 通过 |
| SnapshotSynchronizer > 网络失败写入退避，预算内不再重试 | 7 | 119 ms | 通过 |
| SnapshotSynchronizer > 失败不删除已有快照 | 3 | 118 ms | 通过 |
| SnapshotSynchronizer > 区分未到预售期与校验失败 | 3 | 109 ms | 通过 |
| SnapshotSynchronizer > 更新器声称成功但没有快照时按校验失败处理 | 3 | 96 ms | 通过 |
| SnapshotSynchronizer > 同步完成后为已核验车次补 train_no，受身份预算约束 | 3 | 118 ms | 通过 |
| SnapshotSynchronizer > 默认更新器路径经暂存事务写入快照与账本 | 6 | 96 ms | 通过 |

### `packages/core/test/snapshotPrewarm.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 空闲预建 > 按窗口与预算生成快照，第二次继续补剩余日期 | 6 | 162 ms | 通过 |
| 空闲预建 > 上一轮未结束时并发调用直接跳过 | 3 | 122 ms | 通过 |
| 空闲预建 > stop 之后不再触发定时预建 | 1 | 112 ms | 通过 |
| 空闲预建 > 默认清理过去的旧快照，但远期快照全部保留 | 3 | 123 ms | 通过 |
| 空闲预建 > 显式设置未来窗口时只清理窗口外的远期快照 | 3 | 142 ms | 通过 |
| 空闲预建 > 即使所有快照都早于保留窗口，也至少保留最新一份 | 3 | 95 ms | 通过 |

### `packages/core/test/snapshotStore.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| SqliteSnapshotStore > 乱序写入后按服务日排序，只生成一个数据库 | 5 | 92 ms | 通过 |
| SqliteSnapshotStore > 同一服务日覆盖正文与车次数，不产生重复行 | 4 | 100 ms | 通过 |
| SqliteSnapshotStore > 车次数从表头读取；空内容或 0 车次拒绝写入 | 5 | 93 ms | 通过 |
| SqliteSnapshotStore > readWindow 严格按闭区间过滤，nearest 取最近日期 | 3 | 108 ms | 通过 |
| SqliteSnapshotStore > prune 只保留最新 keep 份 | 3 | 117 ms | 通过 |
| SqliteSnapshotStore > 非法日期拒绝读写 | 4 | 85 ms | 通过 |

### `packages/core/test/datedWindow.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 日期化时刻表窗口 > 同日车次号在不同服务日是两个实例，签名不会合并 | 3 | 99 ms | 通过 |
| 日期化时刻表窗口 > 查询日 12-05 不含只在 12-04 开行的车 | 3 | 100 ms | 通过 |
| 日期化时刻表窗口 > 12-06 查 12-05 深夜始发车：00:10 上车归到 12-05 服务日 | 5 | 98 ms | 通过 |
| 日期化时刻表窗口 > 查询 12-05 不返回 12-06 凌晨才上车的同一趟车 | 1 | 100 ms | 通过 |
| 日期化时刻表窗口 > 未来服务日快照只能用于换乘，不能作为首段上车 | 6 | 108 ms | 通过 |
| 日期化时刻表窗口 > 窗口外的快照不会进入时刻表 | 3 | 123 ms | 通过 |
| 日期化时刻表窗口 > 只有邻日快照时按服务日平移，并提示缺少当天快照 | 3 | 98 ms | 通过 |
| 日期化时刻表窗口 > 没有窗口快照时回退主表 | 4 | 88 ms | 通过 |
| 日期化时刻表窗口 > 只有数据库快照、主表为空时用最近快照建立基础数据并可搜索 | 4 | 108 ms | 通过 |

### `packages/core/test/serviceStatusStore.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| SqliteServiceStatusStore > 按车次与服务日覆盖状态，Unknown 带尝试次数落库 | 3 | 99 ms | 通过 |
| SqliteServiceStatusStore > 批量写入在同一事务里完成 | 3 | 91 ms | 通过 |
| SqliteServiceStatusStore > 快照正文变化后旧状态失效，相同正文不提升 revision | 6 | 122 ms | 通过 |
| SqliteServiceStatusStore > 批量读取只返回当前快照版本的状态 | 2 | 106 ms | 通过 |
| SqliteServiceStatusStore > 历史状态按核验时间清理 | 3 | 105 ms | 通过 |
| SqliteServiceStatusStore > 低优先级来源不能覆盖 12306，Unknown 也不能洗白停运 | 4 | 100 ms | 通过 |

### `packages/core/test/serviceCalendarCache.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 12306 开行状态持久化 > 批量核验受并发与超时上限约束 | 4 | 84 ms | 通过 |
| 12306 开行状态持久化 > 新进程可从仓库读取，TTL 过期后重新核验并覆盖 | 8 | 1.0 ms | 通过 |
| 12306 开行状态持久化 > 网络失败返回 Unknown 时写负缓存，短 TTL 内不重复请求 | 8 | 0.470 ms | 通过 |
| 12306 开行状态持久化 > 快照版本变化后进程内缓存也失效 | 6 | 0.315 ms | 通过 |
| 12306 开行状态持久化 > 只有真正联网核验时才回调 onNetworkCheck | 4 | 0.223 ms | 通过 |

### `packages/core/test/snapshotsMigration.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| snapshots.db 迁移 > 旧库升级后保留现有快照与状态，并写入 schema 版本 | 20 | 172 ms | 通过 |
| snapshots.db 迁移 > v5 升级时把身份表回填进正文，而不是给旧正文留兼容分支 | 5 | 174 ms | 通过 |

### `packages/core/test/identityStore.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| station_name.js 解析 > 只接受三位大写电报码，站名去掉空格和方括号 | 3 | 0.174 ms | 通过 |
| SqliteIdentityStore > 站码导入可重复执行，更新而不是重复插入 | 6 | 100 ms | 通过 |
| SqliteIdentityStore > 车次身份绑定快照 revision，正文变化后旧身份失效 | 5 | 113 ms | 通过 |
| SqliteIdentityStore > 身份变化后同一快照下的旧状态失效 | 4 | 106 ms | 通过 |
| SqliteIdentityStore > 身份晚于状态落库时会回填空的 train_no | 3 | 99 ms | 通过 |
| SqliteIdentityStore > 身份晚到后回写快照正文，而不是只留在身份表 | 3 | 103 ms | 通过 |
| SqliteIdentityStore > 批量读取只返回当前版本的身份，删除服务日会清掉车次身份 | 3 | 99 ms | 通过 |

### `packages/core/test/trainIdentityFetch.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| ServiceCalendar.fetchTrainNumbers > 按前缀合并请求，返回候选车次的 train_no | 2 | 1.6 ms | 通过 |
| ServiceCalendar.fetchTrainNumbers > 预算限制前缀请求数，未覆盖的留给下次 | 2 | 0.182 ms | 通过 |

### `packages/core/test/cancelledTrains.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 停运 tombstone > @cancelled 写入快照后能被解析回 Train.cancelled | 3 | 0.825 ms | 通过 |
| 停运 tombstone > 离线查询直接排除路路通停运车 | 2 | 1.0 ms | 通过 |
| 停运 tombstone > 同一车次号在不同服务日是不同屏蔽实例 | 6 | 103 ms | 通过 |
| 停运 tombstone > 12306 明确 Running 时恢复路路通停运车，并覆盖低优先级状态 | 3 | 94 ms | 通过 |
| 停运 tombstone > 12306 Unknown 不恢复停运车，也不覆盖路路通停运 | 3 | 91 ms | 通过 |

### `packages/core/test/stationDepartureStore.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| station_departure 索引 > 按站与日期区间返回发车，保留停运标记并兼容“站”后缀 | 7 | 94 ms | 通过 |
| station_departure 索引 > 跨多个服务日按日期与发车时间排序 | 1 | 102 ms | 通过 |
| station_departure 索引 > 旧快照没有索引时在查询前回填，快照换版后重建 | 2 | 120 ms | 通过 |
| station_departure 索引 > 无快照或非法区间返回空结果 | 2 | 83 ms | 通过 |

### `packages/core/test/snapshotIdentity.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 快照正文身份 > 在车次行前写 @train_no，在停靠站后写电报码 | 5 | 0.243 ms | 通过 |
| 快照正文身份 > 重复补齐不会叠加元数据，内容哈希只看排班正文 | 3 | 1.1 ms | 通过 |
| 快照正文身份 > 解析器把 @train_no 挂到对应车次，不影响 @cancelled | 3 | 0.637 ms | 通过 |

### `packages/core/test/snapshotCommit.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| StagedSnapshotCommit > 一个事务提交快照、身份、状态与账本 | 10 | 102 ms | 通过 |
| StagedSnapshotCommit > 账本写入失败时正文、状态与身份一起回滚 | 5 | 97 ms | 通过 |
| StagedSnapshotCommit > 手动更新可以只提交快照、状态与身份 | 4 | 95 ms | 通过 |

### `packages/core/test/overnightTransfer.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 多换乘隔夜衔接 > 默认等待 4 小时接不上，开启后可以等到次日 | 4 | 0.383 ms | 通过 |
| 多换乘隔夜衔接 > 长线枢纽即使评分落后也会保留，避免整条路线被束剪掉 | 2 | 0.185 ms | 通过 |
| 多换乘隔夜衔接 > 选项映射与请求默认值 | 8 | 0.110 ms | 通过 |

### `packages/core/test/upstreamCache.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 上游增强持久缓存 > 按 namespace + key 保存 JSON，并随 TTL 过期 | 4 | 91 ms | 通过 |
| 上游增强持久缓存 > 同名 key 覆盖写入，prune 只删过期行 | 4 | 98 ms | 通过 |
| 上游增强持久缓存 > 打开数据库时升级到当前 schema | 2 | 82 ms | 通过 |

### `packages/core/test/trainOverride.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| applyTrainOverrides > 没有覆盖时原样返回 | 1 | 0.063 ms | 通过 |
| applyTrainOverrides > 替换同车次块，保留车次行前的元数据边界 | 3 | 1.6 ms | 通过 |
| applyTrainOverrides > 保留覆盖块自带的 @train_no 与 @cancelled | 2 | 0.085 ms | 通过 |
| applyTrainOverrides > 缺失车次追加到末尾 | 2 | 0.070 ms | 通过 |
| applyTrainOverrides > 重复车次以最后一条为准，空正文忽略 | 3 | 0.090 ms | 通过 |
| normalizeTrainBlock > 去 BOM、统一 LF、去首尾空行 | 1 | 0.031 ms | 通过 |
| isTrainCodeLine > 区分车次行与表头 | 5 | 0.047 ms | 通过 |

### `packages/core/test/trainOverrideStore.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| SqliteTrainOverrideStore > 新增缺失车次后，读取正文与按站索引都能看到 | 4 | 97 ms | 通过 |
| SqliteTrainOverrideStore > 相同内容不升 revision，只刷新核验时间 | 2 | 165 ms | 通过 |
| SqliteTrainOverrideStore > 内容变化才升 revision，并可删除回退 | 3 | 102 ms | 通过 |
| SqliteTrainOverrideStore > 清理快照时一并删除覆盖 | 3 | 109 ms | 通过 |

### `packages/core/test/trainSync.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| syncTrainStops > 补齐缺失车次并落到覆盖表 | 4 | 96 ms | 通过 |
| syncTrainStops > 停站与本地一致时不写覆盖 | 2 | 91 ms | 通过 |
| syncTrainStops > 时刻变化时只更新该车次覆盖 | 3 | 96 ms | 通过 |
| syncTrainStops > 站名只差后缀时沿用本地站名，不算变化 | 1 | 91 ms | 通过 |
| syncTrainStops > 12306 返回停站明显偏少时保留本地 | 3 | 88 ms | 通过 |
| syncTrainStops > 缺快照或缺 train_no 时跳过且不写库 | 3 | 81 ms | 通过 |

### `packages/core/test/trainDiscovery.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| discoverWindowTrains > 只在两站都出现的车次里找缺失，并写入覆盖 | 3 | 93 ms | 通过 |
| discoverWindowTrains > 车站大屏结果命中缓存后不再请求 | 5 | 86 ms | 通过 |
| discoverWindowTrains > 两站交集为空时，按出发站大屏的终到站兜底补车次 | 3 | 86 ms | 通过 |
| discoverWindowTrains > 终到站不匹配时不拉停站，避免把预算花在无关方向 | 3 | 78 ms | 通过 |
| discoverWindowTrains > 反方向车次不参与交集候选 | 3 | 78 ms | 通过 |
| discoverWindowTrains > 终到查询起点的反方向车次不参与交集候选 | 3 | 81 ms | 通过 |
| discoverWindowTrains > 旧缓存里的终到查询起点反方向车次也会被过滤 | 5 | 77 ms | 通过 |
| discoverWindowTrains > 换乘段仍按换乘站与终点的交集补全 | 3 | 84 ms | 通过 |
| discoverWindowTrains > 本地有车次但缺查询起点时重新校正停站 | 3 | 87 ms | 通过 |
| discoverWindowTrains > 本地以查询终点为终到站时不再重复校正 | 3 | 78 ms | 通过 |
| discoverWindowTrains > 本地缺终点且该站不是终到站时重新校正 | 3 | 91 ms | 通过 |
| discoverWindowTrains > 预算为 0 时不取停站 | 4 | 83 ms | 通过 |
| discoverWindowTrains > 预算不够时返回剩余未补车次数 | 3 | 99 ms | 通过 |
| discoverWindowTrains > 停站顺序不经过查询区间时跳过 | 3 | 87 ms | 通过 |
| discoverWindowTrains > 车站大屏失败时返回原因，不抛错 | 5 | 85 ms | 通过 |
| discoverWindowTrains > 没有该日快照时不算一次发现尝试 | 2 | 75 ms | 通过 |
| discoverWindowTrains > 区分停站失败与跳过，并写入发现观测 | 5 | 91 ms | 通过 |
| discoverWindowTrains > 缺少 train_no 的候选单独归因 | 2 | 89 ms | 通过 |
| discovery cache namespace > 使用独立 namespace | 1 | 0.063 ms | 通过 |
| collectTransferTargets > 取每趟行程最后一段的出发站与服务日 | 1 | 0.354 ms | 通过 |
| collectTransferTargets > 同名换乘站只算一次 | 1 | 0.067 ms | 通过 |
| discoverTransferSegments > 逐个换乘站补全换乘段，跳过查询起点 | 6 | 102 ms | 通过 |
| discoverTransferSegments > 预算为 0 时不发起任何大屏请求 | 2 | 86 ms | 通过 |

### `packages/core/test/plannerCacheStore.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 规划缓存文件 > 按数据作用域保存字符串，并能在新实例中恢复 | 4 | 82 ms | 通过 |
| 规划缓存文件 > 按 TTL 过期并清理 | 3 | 67 ms | 通过 |
| 规划缓存文件 > 容量满时淘汰最久未命中的行 | 3 | 80 ms | 通过 |
| 规划缓存文件 > 轮次前沿按数据作用域明文保存，并能在新实例中恢复 | 3 | 79 ms | 通过 |
| 规划缓存文件 > 轮次前沿按 TTL 过期并清理 | 3 | 69 ms | 通过 |
| 规划缓存文件 > 轮次前沿容量满时按 LRU 淘汰 | 3 | 78 ms | 通过 |

### `packages/core/test/plannerFrontier.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 轮次前沿编码 > 隐藏前驱随可见标签一起写入，并能在恢复后回溯 | 6 | 0.734 ms | 通过 |
| 轮次前沿编码 > 前驱成环的坏数据被拒绝 | 1 | 0.091 ms | 通过 |
| 轮次前沿编码 > 同时恢复中间前沿与终点候选 | 5 | 0.139 ms | 通过 |
| 轮次前沿编码 > 旧载荷没有终点候选时回退到中间前沿 | 1 | 0.064 ms | 通过 |

### `packages/core/test/discoveryStatsStore.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| SqliteDiscoveryStatsStore > 同一服务日、站对与来源累加计数，保留最后一次状态 | 4 | 84 ms | 通过 |
| SqliteDiscoveryStatsStore > 把跳过原因收敛为稳定桶 | 4 | 0.074 ms | 通过 |
| SqliteDiscoveryStatsStore > 按服务日区间与车站过滤 | 3 | 87 ms | 通过 |
| SqliteDiscoveryStatsStore > 聚合换乘段重查前后的方案数 | 2 | 81 ms | 通过 |

### `packages/core/test/provenance.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 派生数据来源 > 接驳按站对、自动接驳按规则、手动补站按行记录 | 6 | 0.813 ms | 通过 |
| 派生数据来源 > 来源记录按指纹去重，并在内容变化时清理旧行 | 9 | 84 ms | 通过 |

### `packages/core/test/plannerCache.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 规划缓存 > 同条件第二次查询直接命中，结果一致 | 4 | 0.528 ms | 通过 |
| 规划缓存 > 只改显示条数时复用同一份候选池 | 3 | 0.140 ms | 通过 |
| 规划缓存 > 命中返回副本，调用方改写不会污染缓存 | 2 | 0.129 ms | 通过 |
| 规划缓存 > 出发时间窗变化时重新规划，不返回旧结果 | 3 | 0.227 ms | 通过 |
| 规划缓存 > 标签上限变化时按新上限重新规划 | 1 | 0.150 ms | 通过 |
| 规划缓存 > 同一出发站换终点时复用轮次前沿，最终候选仍按终点组装 | 5 | 0.282 ms | 通过 |
| 规划缓存 > 出发时间窗变化会同时失效前沿与候选池 | 4 | 0.190 ms | 通过 |
| 规划缓存 > 标签上限变化会同时失效前沿与候选池 | 2 | 0.163 ms | 通过 |
| 规划缓存 > 不同起点的前沿缓存有上限，不会无限增长 | 1 | 0.209 ms | 通过 |
| 规划缓存 > 跨 Planner 实例从持久层恢复候选池 | 3 | 1.0 ms | 通过 |
| 规划缓存 > 时刻表内容变化后持久缓存失效 | 2 | 0.328 ms | 通过 |
| 规划缓存 > 持久层坏数据会被删除并回退到重新规划 | 3 | 0.315 ms | 通过 |
| 规划缓存 > 跨 Planner 实例恢复轮次前沿，换终点仍按当前数据组装 | 5 | 0.405 ms | 通过 |
| 规划缓存 > 时刻表内容变化后轮次前沿失效 | 2 | 0.253 ms | 通过 |
| 规划缓存 > 轮次前沿坏数据会被删除并回退到重新规划 | 3 | 0.222 ms | 通过 |
| 规划缓存 > 轮次前沿能恢复同城接驳标签 | 3 | 0.293 ms | 通过 |

### `packages/core/test/plannerProfile.test.ts`

覆盖：性能档位的每站标签上限。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 性能档位的标签上限 > 构造参数控制中间站标签数，终点候选不受上限截断 | 4 | 0.529 ms | 通过 |
| 性能档位的标签上限 > 单次查询携带标签上限，并把非法值夹到至少 1 | 4 | 0.267 ms | 通过 |
| 性能档位的标签上限 > 同一 Planner 的不同档位查询各自缓存，不互相覆盖 | 5 | 0.291 ms | 通过 |

### `packages/core/test/queryIsolation.test.ts`

覆盖：跨目的地复用、调用方选项只读与并发紧凑标记。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 查询状态隔离 > 同一多换乘实例切换目的地后，结果与全新实例一致 | 1 | 288 ms | 通过 |
| 查询状态隔离 > 搜索不把卧铺规则与屏蔽车次写回调用方选项 | 2 | 295 ms | 通过 |
| 查询状态隔离 > 并发搜索不会清除另一条查询的紧凑换乘标记 | 1 | 716 ms | 通过 |
| 查询状态隔离 > 并发搜索不会把另一档性能配置的标签上限带进本次规划 | 1 | 217 ms | 通过 |

### `packages/core/test/searchRun.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| SearchRunner > 没有乘车日时不触达同步与补全 | 5 | 1.8 ms | 通过 |
| SearchRunner > if-missing 缺快照时先同步，再直达补全，最后搜索 | 5 | 0.401 ms | 通过 |
| SearchRunner > 已有快照时 if-missing 不重复同步 | 2 | 0.111 ms | 通过 |
| SearchRunner > always 即使已有快照也会同步 | 2 | 0.131 ms | 通过 |
| SearchRunner > 换乘段补全在搜索后执行，changed 时重跑一次搜索并记录规划效果 | 4 | 0.170 ms | 通过 |
| SearchRunner > 补全失败只记录日志，不影响搜索结果 | 4 | 0.174 ms | 通过 |
| SearchRunner > 同步失败时返回 failed，并在无快照时跳过直达补全 | 4 | 0.188 ms | 通过 |
| SearchRunner > 同步失败后在退避期内不重复请求 | 3 | 0.181 ms | 通过 |
| SearchRunner > 汇总补全剩余量并生成提示 | 2 | 0.119 ms | 通过 |

### `packages/core/test/snapshotWorkspace.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| SnapshotWorkspace > 多个 store 共用连接，事务失败时一起回滚 | 5 | 77 ms | 通过 |
| SnapshotWorkspace > 同步器复用工作区连接，关闭同步器不释放共享连接 | 5 | 101 ms | 通过 |

### `packages/core/test/searchDebt.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 搜索债权回归 > 10.9 终点候选不受中间站标签上限截断 | 2 | 0.494 ms | 通过 |
| 搜索债权回归 > 10.10 不满足到达窗的标签不能淘汰合法终点候选 | 3 | 0.115 ms | 通过 |

### `packages/ui-web/test/build.test.ts`

覆盖：生产构建、清单校验与失败保护。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| Web 构建的数据发布 > 缺少清单时构建成功，产物自带与数据一致的清单 | 8 | 10 ms | 通过 |
| Web 构建的数据发布 > 已有清单与数据不一致时拒绝构建 | 1 | 0.855 ms | 通过 |
| Web 构建的数据发布 > 缺少内置数据文件时明确失败，而不是静默跳过 | 1 | 0.642 ms | 通过 |

### `packages/ui-web/test/searchRequest.test.ts`

覆盖：页面状态到查询请求的转换。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| UI 搜索请求适配 > 全软卧开关映射到引擎字段 | 2 | 0.210 ms | 通过 |
| UI 搜索请求适配 > 缺省时沿用产品默认值 | 4 | 0.067 ms | 通过 |
| UI 搜索请求适配 > 不限出发时间覆盖起止时间 | 3 | 0.067 ms | 通过 |
| UI 搜索请求适配 > 必经站开关决定是否复用换乘站文本 | 4 | 0.105 ms | 通过 |
| UI 搜索请求适配 > 车型勾选决定请求中的车型集合 | 1 | 0.042 ms | 通过 |

### `packages/ui-web/test/onlineEnhancement.test.ts`

覆盖：余票 / 票价 / 批量查询 / 正晚点解析、降级与限流。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 12306 样本契约 > 解析站名表与电报码 | 4 | 0.089 ms | 通过 |
| 12306 样本契约 > 按字段下标解析指定车次余票 | 11 | 0.321 ms | 通过 |
| 12306 样本契约 > 识别可积分兑换标志与折扣串 | 3 | 0.089 ms | 通过 |
| 12306 样本契约 > 短行和空行不会越界 | 2 | 0.026 ms | 通过 |
| 12306 样本契约 > 解析成人票价，兼容元与角两种写法 | 5 | 0.178 ms | 通过 |
| 12306 样本契约 > 余票路径只接受 leftTicket/queryX | 3 | 0.057 ms | 通过 |
| 12306 样本契约 > 识别正点、晚点与未知返回 | 9 | 0.224 ms | 通过 |
| 在线查询参数 > 接受完整参数 | 1 | 0.137 ms | 通过 |
| 在线查询参数 > 拒绝非法车次、日期和缺失站点 | 3 | 0.051 ms | 通过 |
| 在线查询参数 > 批量请求按输入顺序去重 | 1 | 0.153 ms | 通过 |
| 在线查询参数 > 批量请求拒绝空数组、超限与非法段 | 4 | 0.066 ms | 通过 |
| 在线增强编排 > 串联站名、会话、余票与正晚点，且输出不含 Cookie | 27 | 2.2 ms | 通过 |
| 在线增强编排 > 票价失败时保留余票，只降级票价 | 4 | 0.337 ms | 通过 |
| 在线增强编排 > 持久缓存命中后，新实例不再请求上游 | 4 | 0.343 ms | 通过 |
| 在线增强编排 > 整条结果过期后仍复用票价缓存 | 3 | 0.306 ms | 通过 |
| 在线增强编排 > 上游失败时整体降级而不抛出 | 4 | 253 ms | 通过 |
| 在线增强编排 > 12306 正常返回但没有该车次时标记为查无此车 | 5 | 0.491 ms | 通过 |
| 在线增强编排 > 直达售罄时按停站切分并返回车内换座方案 | 7 | 2.0 ms | 通过 |
| 在线增强编排 > 跨零点时第二段按切分站发车日查询 | 3 | 0.666 ms | 通过 |
| 在线增强编排 > 上车站已跨日时，切分站日期以本次上车日为基准 | 3 | 0.685 ms | 通过 |
| 在线增强编排 > 分段没有同时有票时返回空方案而不是失败 | 3 | 0.452 ms | 通过 |
| 在线增强编排 > 没有中途停站时不发起余票请求 | 3 | 0.159 ms | 通过 |
| 在线增强编排 > 分段查询全部失败时标记为不可用 | 3 | 251 ms | 通过 |
| 在线增强编排 > 接口切换路径时记录警告并重试一次 | 3 | 1.3 ms | 通过 |

### `packages/ui-web/test/onlineContract.test.ts`

覆盖：12306 样本契约比较与离线回放。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 契约字段形态 > 按叶子路径与类型列出 JSON 形态 | 1 | 0.688 ms | 通过 |
| 契约字段形态 > 忽略新增字段，报告缺失与改型 | 1 | 0.268 ms | 通过 |
| 联网契约检查的回放 > 样本全部通过且报告不包含 Cookie | 8 | 1.7 ms | 通过 |
| 联网契约检查的回放 > 余票字段改型时报告路径漂移 | 4 | 0.364 ms | 通过 |

### `packages/ui-web/test/onlineSummary.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 在线摘要纯函数 > 按 UTC 日期平移并识别可售席别 | 6 | 0.154 ms | 通过 |
| 在线摘要纯函数 > 只统计有票席别的最低价 | 3 | 0.115 ms | 通过 |
| 在线摘要纯函数 > 跨天车次按出发分钟数取对应日期 | 2 | 0.232 ms | 通过 |
| 在线摘要纯函数 > 汇总整条方案：全部有票、部分无票、不可用、缺段与缺价 | 7 | 0.375 ms | 通过 |
| 在线摘要纯函数 > 首屏批量只取整份方案，去重并守住 8 段上限 | 4 | 0.440 ms | 通过 |
| 在线摘要纯函数 > 按已知总价升序，未知价格保持原顺序 | 2 | 0.174 ms | 通过 |
| 在线摘要纯函数 > 只看有票只保留已确认全部有票的方案 | 2 | 0.107 ms | 通过 |

### `packages/ui-web/test/searchProfile.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| currentSearchProfile > 窄屏返回 mobile | 1 | 0.104 ms | 通过 |
| currentSearchProfile > 宽屏返回 desktop | 1 | 0.047 ms | 通过 |
| currentSearchProfile > 无 window 时回退 desktop | 1 | 0.017 ms | 通过 |

### `packages/ui-web/test/stateDefaults.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| Web 搜索默认值 > 默认不启用紧凑换乘，严格按最小换乘过滤 | 2 | 0.024 ms | 通过 |

### `packages/ui-web/test/seatChange.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 车内换座停站切分 > 站名匹配容忍“站”后缀 | 3 | 0.039 ms | 通过 |
| 车内换座停站切分 > 优选中点附近的切分站，并限制数量 | 2 | 0.116 ms | 通过 |
| 车内换座停站切分 > 没有中途停站或方向相反时返回空 | 3 | 0.038 ms | 通过 |
| 车内换座停站切分 > 解析停站时刻的日期前缀 | 4 | 0.090 ms | 通过 |
| 车内换座停站切分 > 切分站保留日期偏移 | 1 | 0.045 ms | 通过 |

### `packages/cli/test/args.test.ts`

覆盖：CLI 参数解析、校验和错误处理。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| parseArgv > 支持 --key value 与 --key=value | 4 | 0.171 ms | 通过 |
| parseArgv > 布尔开关不吞掉后面的裸词 | 2 | 0.042 ms | 通过 |
| parseArgv > -- 之后全部按位置参数处理 | 3 | 0.028 ms | 通过 |
| parseArgv > 缺少值的选项在读取时报 UsageError | 1 | 0.066 ms | 通过 |
| 参数校验 > 未知参数不会被静默忽略 | 1 | 0.088 ms | 通过 |
| 参数校验 > 整数范围校验 | 3 | 0.128 ms | 通过 |
| 参数校验 > 位置参数个数校验 | 1 | 0.055 ms | 通过 |
| 参数校验 > 列表支持逗号、中文逗号和空白分隔 | 1 | 0.073 ms | 通过 |

### `packages/cli/test/search.test.ts`

覆盖：CLI search/info/stops 与 JSON 输出。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| train-transfer CLI > search 输出可解析的 JSON 方案 | 9 | 434 ms | 通过 |
| train-transfer CLI > info 报告数据规模 | 3 | 284 ms | 通过 |
| train-transfer CLI > 用法错误退出码为 2 且 JSON 模式下仍可解析 | 3 | 25 ms | 通过 |
| train-transfer CLI > stops 按车次返回停靠站 | 4 | 393 ms | 通过 |
| train-transfer CLI > 用仓库种子查询时把快照库写进本机 state | 2 | 448 ms | 通过 |
| train-transfer CLI > --dates 按乘车日分组，不合并不同日期的车次 | 5 | 194 ms | 通过 |
| train-transfer CLI > 跨 CLI 进程复用缓存目录里的规划候选池 | 4 | 240 ms | 通过 |
| train-transfer CLI > 跨 CLI 进程复用同一出发站的轮次前沿 | 4 | 243 ms | 通过 |

### `packages/cli/test/update.test.ts`

覆盖：更新日期解析与校验。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 更新参数 > 日期按本地时区往返 | 4 | 0.214 ms | 通过 |
| 更新参数 > 拒绝不存在的日期和错误格式 | 2 | 0.063 ms | 通过 |
| 更新参数 > 可写目录接受显式目录，并拒绝不存在的目录 | 2 | 0.408 ms | 通过 |
| 更新参数 > 本机目录缺失时不会回退到仓库种子 | 1 | 0.151 ms | 通过 |

### `packages/cli/test/dataCheck.test.ts`

覆盖：data-check 缺失、严格、生成和篡改场景。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| data-check > 缺少清单时通过但给出警告 | 4 | 149 ms | 通过 |
| data-check > --strict 把清单缺失当作失败 | 3 | 114 ms | 通过 |
| data-check > --write-manifest 生成清单后可正常校验 | 5 | 162 ms | 通过 |
| data-check > 文件被改动后返回非零并报告哈希差异 | 4 | 170 ms | 通过 |

### `packages/cli/test/searchMatrix.test.ts`

覆盖：真实数据上的查询筛选矩阵。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| CLI 真实查询矩阵 > 时间窗查询返回结构自洽的方案 | 60 | 445 ms | 通过 |
| CLI 真实查询矩阵 > 最多 0 次中转时只返回直达方案 | 10 | 442 ms | 通过 |
| CLI 真实查询矩阵 > 多换乘模式遵守最多 2 次中转 | 13 | 1.73 s | 通过 |
| CLI 真实查询矩阵 > 次日到达筛选只保留次日 08:00 前到达 | 4 | 443 ms | 通过 |
| CLI 真实查询矩阵 > 车型与禁用车次筛选同时生效 | 64 | 429 ms | 通过 |
| CLI 真实查询矩阵 > 同城出发会纳入北京南等车站 | 4 | 434 ms | 通过 |

### `packages/cli/test/testReport.test.ts`

覆盖：测试报告解析、渲染和文件写入。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 测试报告生成器 > 解析 JUnit 的单元素和多元素结构 | 8 | 0.610 ms | 通过 |
| 测试报告生成器 > 渲染人类可读的 Markdown 和失败详情 | 11 | 2.4 ms | 通过 |
| 测试报告生成器 > 按秒和毫秒格式化耗时 | 3 | 0.025 ms | 通过 |
| 测试报告生成器 > 把类型检查失败输出写入报告 | 2 | 0.177 ms | 通过 |
| 测试报告生成器 > 原子写入报告文件并保证结尾换行 | 1 | 0.380 ms | 通过 |

### `packages/cli/test/snapshots.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| snapshots 命令 > 空数据目录列出 0 份快照 | 5 | 109 ms | 通过 |
| snapshots 命令 > 不带子命令默认盘点 | 2 | 115 ms | 通过 |
| snapshots 命令 > prewarm 单次预建按预算入队，不联网也能给出窗口 | 6 | 160 ms | 通过 |
| snapshots 命令 > prune 删除保留窗口之外的快照 | 5 | 155 ms | 通过 |
| snapshots 命令 > prune 默认只清理过去，未来快照全部保留 | 5 | 164 ms | 通过 |
| snapshots 命令 > prune 至少保留最新一份快照，即使它远早于保留窗口 | 3 | 125 ms | 通过 |
| snapshots 命令 > budget=0 只盘点入队，不联网也不生成快照 | 8 | 146 ms | 通过 |
| snapshots 命令 > sync 缺少 --date 返回用法错误 | 2 | 24 ms | 通过 |
| snapshots 命令 > identity budget=0 只盘点已核验车次，不联网 | 6 | 171 ms | 通过 |
| snapshots 命令 > 写操作不会回退到仓库种子数据 | 15 | 132 ms | 通过 |
| snapshots 命令 > 仓库种子目录默认把快照库放到本机 state | 3 | 0.614 ms | 通过 |
| snapshots 命令 > station 按日期区间返回某站发车 | 5 | 122 ms | 通过 |
| snapshots 命令 > discovery-stats 汇总补全产出与换乘重查效果 | 5 | 108 ms | 通过 |

### `packages/cli/test/provenance.test.ts`

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| provenance 命令 > 盘点接驳、手动补站、站台与站点文件来源 | 10 | 115 ms | 通过 |
| provenance 命令 > 内容未变时重复查询保持首次核验时间 | 4 | 150 ms | 通过 |

### `packages/data-manifest/test/manifest.test.ts`

覆盖：数据清单生成、原子写入、SHA-256 校验与构建期兜底。

| 用例 | 断言 | 耗时 | 结果 |
| --- | ---: | ---: | --- |
| 数据清单 > 按时刻表头和 5 个生成文件计算清单 | 8 | 0.468 ms | 通过 |
| 数据清单 > 写入后可读且校验通过 | 2 | 0.548 ms | 通过 |
| 数据清单 > 文件被改动后报告大小和哈希差异 | 2 | 0.416 ms | 通过 |
| 数据清单 > 缺少清单时明确报错 | 2 | 0.260 ms | 通过 |
| 数据清单 > 缺少清单时按当前数据生成，但不写回数据目录 | 4 | 0.276 ms | 通过 |
| 数据清单 > 已有清单与数据不一致时拒绝使用 | 1 | 0.442 ms | 通过 |
| 数据清单 > 清单是原子写入的合法 JSON | 2 | 0.316 ms | 通过 |

## 失败详情

无。

## 复现方式

```bash
bun test packages/core/test packages/data-manifest/test packages/cli/test packages/ui-web/test
bun run typecheck
```

重新生成这份报告：

```bash
bun run test:report
```

从已有 JUnit 报告渲染，不重复运行测试：

```bash
bun run test:report -- --from-junit /tmp/train-transfer-junit.xml
```

## 说明

- 模块耗时来自单次运行，主要用于发现慢测试，不作为性能基准。
- 真实数据测试依赖 `data/base` 的当前版本；数据更新后，固定站点或时间窗断言可能需要同步调整。
