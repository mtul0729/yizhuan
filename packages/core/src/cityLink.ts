import type { PlatformBridge } from './bridge';
import type { TimetableData } from './timetable';
import type { CityLink, CityLinkSource } from './types';
import { cityLinkSourcePriority } from './provenance';
import { haversine, joinPath, parseIntStrict, splitLines } from './text';

/** 同城接驳关系：显式表格 + 站名前缀 + 距离估算。 */
export class CityLinkBuilder {
  static async build(data: TimetableData, bridge: PlatformBridge, dataDir: string): Promise<void> {
    const excluded = new Set<string>();
    const explicitPairs = new Set<string>();
    const officialPairs = new Set<string>();
    const provenance = {
      checkedAt: new Date().toISOString(),
      dataVersion: data.dataVersion || '',
    };

    let lines: string[] = [];
    try {
      if (await bridge.exists(joinPath(dataDir, '假同城车站.txt'))) {
        lines = splitLines(await bridge.readText(joinPath(dataDir, '假同城车站.txt')));
      }
    } catch (_error) {
      lines = [];
    }
    for (let i = 0; i < lines.length; i++) {
      const parts = lines[i].split('\t');
      if (parts.length < 2) continue;
      const a = parts[0].trim();
      const b = parts[1].trim();
      if (!a || !b) continue;
      excluded.add(CityLinkBuilder.pairKey(a, b));
    }

    lines = [];
    try {
      if (await bridge.exists(joinPath(dataDir, '同城车站.txt'))) {
        lines = splitLines(await bridge.readText(joinPath(dataDir, '同城车站.txt')));
      }
    } catch (_error) {
      lines = [];
    }
    for (let i = 0; i < lines.length; i++) {
      const parts = lines[i].split('\t');
      if (parts.length < 3) continue;
      const a = parts[0].trim();
      const b = parts[1].trim();
      const minutes = parseIntStrict(parts[2].trim());
      if (Number.isNaN(minutes) || minutes <= 0) continue;
      const ia = data.findStation(a);
      const ib = data.findStation(b);
      if (ia < 0 || ib < 0 || ia === ib) continue;
      CityLinkBuilder.addLink(data, ia, ib, minutes, 'local', provenance);
      explicitPairs.add(CityLinkBuilder.pairKey(a, b));
    }

    // 12306 官方同城换乘时间：只补本地表没有的站对，且不覆盖人工排除项。
    // relay_time 是保守下限（常见 90 分钟，郑州相关 240 分钟），因此排在本地表之后。
    lines = [];
    try {
      if (await bridge.exists(joinPath(dataDir, '同城换乘时间.txt'))) {
        lines = splitLines(await bridge.readText(joinPath(dataDir, '同城换乘时间.txt')));
      }
    } catch (_error) {
      lines = [];
    }
    for (let i = 0; i < lines.length; i++) {
      const parts = lines[i].split('\t');
      if (parts.length < 3 || parts[0].trim().startsWith('#')) continue;
      const a = parts[0].trim();
      const b = parts[1].trim();
      const minutes = parseIntStrict(parts[2].trim());
      if (!a || !b || Number.isNaN(minutes) || minutes <= 0) continue;
      const key = CityLinkBuilder.pairKey(a, b);
      if (excluded.has(key) || explicitPairs.has(key)) continue;
      const ia = data.findStation(a);
      const ib = data.findStation(b);
      if (ia < 0 || ib < 0 || ia === ib) continue;
      CityLinkBuilder.addLink(data, ia, ib, minutes, 'official', provenance);
      officialPairs.add(key);
    }

    // 自动同城：首两字相同的站名分组；互为前缀且后缀合法；有坐标时 ≤35km
    const groups = new Map<string, number[]>();
    for (let i = 0; i < data.stations.length; i++) {
      const nm = data.stations[i].name;
      if (nm.length < 2) continue;
      const key = nm.slice(0, 2);
      let list = groups.get(key);
      if (!list) {
        list = [];
        groups.set(key, list);
      }
      list.push(i);
    }

    groups.forEach((list) => {
      if (list.length < 2) return;
      for (let i = 0; i < list.length; i++) {
        for (let j = i + 1; j < list.length; j++) {
          const a = data.stations[list[i]];
          const b = data.stations[list[j]];
          const key = CityLinkBuilder.pairKey(a.name, b.name);
          if (excluded.has(key) || explicitPairs.has(key) || officialPairs.has(key)) continue;
          if (!CityLinkBuilder.isPrefixPair(a.name, b.name)) continue;
          // 显式表是权威来源；这里只兜底未来/未知站对。
          // 占位坐标被视为无坐标：同城站对保守取 35 分钟，而非原先的 60。
          let minutes = 35;
          if (a.hasCoord && b.hasCoord) {
            const km = haversine(a.lon, a.lat, b.lon, b.lat);
            if (km > 35.0) continue;
            // 经纬度被错误复用（距离≈0）同样按无坐标处理。
            if (km >= 0.3) {
              // 公路距离=球面距离×1.25，城市有效车速 30km/h，+9 分钟进出站。
              minutes = Math.round((km * 1.25 / 30) * 60 + 9);
              if (minutes < 15) minutes = 15;
              if (minutes > 110) minutes = 110;
            }
          }
          CityLinkBuilder.addLink(data, a.id, b.id, minutes, 'auto', provenance);
        }
      }
    });
  }

  private static pairKey(a: string, b: string): string {
    return a <= b ? a + '\u0001' + b : b + '\u0001' + a;
  }

  private static isPrefixPair(a: string, b: string): boolean {
    const short = a.length <= b.length ? a : b;
    const long = a.length <= b.length ? b : a;
    if (long.indexOf(short) !== 0) return false;
    const diff = long.length - short.length;
    if (diff <= 0 || diff > 3) return false;
    const suffix = long.slice(short.length);
    const ok = ['东', '西', '南', '北', '东站', '西站', '南站', '北站', '机场', '新区', '港', '城', '东广场', '西广场', '北站', '南站'];
    return ok.indexOf(suffix) >= 0;
  }

  private static addLink(
    data: TimetableData, a: number, b: number, minutes: number, source: CityLinkSource,
    provenance: { checkedAt: string; dataVersion: string },
  ): void {
    if (a < 0 || b < 0 || a === b) return;
    const sa = data.stations[a];
    for (let i = 0; i < sa.links.length; i++) if (sa.links[i].to === b) return;
    sa.links.push({
      to: b,
      minutes,
      source,
      sourcePriority: cityLinkSourcePriority(source),
      checkedAt: provenance.checkedAt,
      dataVersion: provenance.dataVersion,
    });
    const sb = data.stations[b];
    for (let i = 0; i < sb.links.length; i++) if (sb.links[i].to === a) return;
    sb.links.push({
      to: a,
      minutes,
      source,
      sourcePriority: cityLinkSourcePriority(source),
      checkedAt: provenance.checkedAt,
      dataVersion: provenance.dataVersion,
    });
  }
}
