# 数据目录说明

公开仓库只跟踪 `public` 分发边界的数据文件：

- `同城车站-公开知识.txt`：人工整理的常见同城站对和保守时耗估算；
- `假同城车站.txt`：人工维护的误判排除表；
- `普速卧铺规则.txt`：人工维护的席别判定规则；
- `手动停靠站.txt`：人工补录的停靠站；
- `车站补充.txt`：时刻表当前没有、但应进入联想的车站；
- `车站排除.txt`：从联想和同城索引隐藏的车站。

`数据清单.json` 由 `yizhuan update` 或 `yizhuan data-check --write-manifest`
在本机生成，绑定当前数据版本，不提交到公开仓库。

时刻表、站台、完整同城表和 12306 relay 时间都是
`source-required`，默认被 `.gitignore` 忽略，不得提交到公开仓库，也不得打进
公开 APK。它们由用户导入数据包，或由用户配置的 `source.json` 按需获取。
来源和分发边界登记在 `packages/data-manifest/src/dataFiles.ts`；新克隆仓库
只有上列公开文件，不会因为缺少上游数据而把整份数据提交回来。

站全集由时刻表站和 `车站补充.txt` 组成。

`火车站经纬度.txt` 不由 `yizhuan update` 生成。维护者用 OSM extract
（Geofabrik 中国，`railway=station/halt`）和 Wikidata 快照离线运行
`scripts/gen-station-coordinates.mjs` 重建，只作为 `scripts/gen-samecity-table.mjs`
的离线输入，不进入数据清单或运行时；用户不需要申请地图 key。生成结果含
OpenStreetMap 数据，按 ODbL 使用并保留
`© OpenStreetMap contributors` 署名；Wikidata 部分为 CC0。

需要查询时，请导入你信任来源的数据包：

```bash
yizhuan data import --from <数据包目录>
```

数据包由 `base/` 静态参考文件和 `state/` 状态种子组成，可以用本机已有数据
导出：

```bash
yizhuan data export --profile seed --date YYYY-MM-DD \
  --data-dir <本机数据目录> --out <数据包目录> --with-base
```

请只与信任的人分享数据包。数据来源、使用范围和合规责任由分享者与使用者自行
承担；本项目不托管、不镜像、也不承诺任何数据下载渠道。
