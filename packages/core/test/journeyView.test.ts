import { describe, expect, it } from 'bun:test';
import {
  Journey,
  JourneyFormatter,
  TimetableData,
  buildJourneyView,
  journeyHeaderText,
  journeyTightTransferText,
  journeyViewLineText,
  journeyViewText,
  type CityLeg,
  type JourneyView,
  type Leg,
} from '../src/index';
import textCases from './fixtures/journeyTextCases.json';

function sample(): { journey: Journey; data: TimetableData } {
  const data = new TimetableData();
  const jia = data.newStation('甲');
  const yi = data.newStation('乙');
  const bing = data.newStation('丙');
  const ding = data.newStation('丁');
  data.platforms.set('G1\t甲', '1');
  data.platforms.set('G1\t乙', '2');

  const first: Leg = {
    trainId: 0, code: 'G1', fromStation: jia, toStation: yi,
    depAbs: 8 * 60, arrAbs: 10 * 60, serviceDate: '2026-12-05',
  };
  const city: CityLeg = {
    fromStation: yi, toStation: bing,
    startAbs: 10 * 60, endAbs: 10 * 60 + 20, minutes: 20,
  };
  const second: Leg = {
    trainId: 1, code: 'D2', fromStation: bing, toStation: ding,
    depAbs: 10 * 60 + 30, arrAbs: 12 * 60, serviceDate: '2026-12-05',
  };
  const journey = new Journey();
  journey.legs = [first, second];
  journey.cityLegs = [city];
  journey.sequence = [first, city, second];
  journey.firstDep = first.depAbs;
  journey.arrival = second.arrAbs;
  journey.highSpeedLegs = 1;
  return { journey, data };
}

describe('行程展示 DTO', () => {
  it('一次推导摘要、等待、车次、站台、同城接驳与到达行', () => {
    const { journey, data } = sample();
    const view = buildJourneyView(journey, data, {
      index: 3,
      tight: { gapMinutes: 10, minTransferMinutes: 15, savedMinutes: 5 },
    });

    expect(view.index).toBe(3);
    expect(view.header.text).toBe(
      '全程 4小时0分钟，换乘 1 次（其中高铁 1 段），同城接驳 1 段，车上约 3小时30分钟',
    );
    expect(view.header.durationMinutes).toBe(240);
    expect(view.header.rideMinutes).toBe(210);
    expect(view.transferCount).toBe(1);
    expect(view.departText).toBe('08:00');
    expect(view.arriveText).toBe('12:00');
    expect(view.lines.map((line) => line.kind)).toEqual([
      'leg', 'city', 'wait', 'leg', 'arrive',
    ]);

    const leg = view.lines[0];
    if (leg.kind !== 'leg') throw new Error('首行应为车次');
    expect(leg).toMatchObject({
      trainCode: 'G1',
      fromStation: '甲',
      toStation: '乙',
      departText: '08:00',
      arriveText: '10:00',
      durationMinutes: 120,
      durationText: '2小时0分钟',
      fromPlatform: '1',
      toPlatform: '2',
    });

    const city = view.lines[1];
    if (city.kind !== 'city') throw new Error('第二行应为同城接驳');
    expect(city).toMatchObject({
      fromStation: '乙', toStation: '丙', minutes: 20,
      startText: '10:00', endText: '10:20',
    });

    expect(view.lines[2]).toEqual({ kind: 'wait', minutes: 30 });
    expect(view.tight).toEqual({ gapMinutes: 10, minTransferMinutes: 15, savedMinutes: 5 });
  });

  it('文本适配器与旧 JourneyFormatter 输出一致，并带紧凑换乘事实', () => {
    const { journey, data } = sample();
    const view = buildJourneyView(journey, data);
    expect(journeyViewText(view)).toBe(JourneyFormatter.describeBodyWithBaseDay(journey, data, 0));
    expect(journeyViewText(view, { index: true }).startsWith('1）全程 ')).toBe(true);

    const tight = buildJourneyView(journey, data, {
      tight: { gapMinutes: 10, minTransferMinutes: 15, savedMinutes: 5 },
    });
    const text = journeyViewText(tight);
    expect(text).toContain('⚡ 最短一次换乘 10 分钟（比最小换乘少 5 分钟，需抓紧）');
    expect(text).toContain('    等待 30 分钟\r\n');
    expect(text).toContain('甲 08:00 〔1站台〕 → 乙 10:00 〔2站台〕  G1（2小时0分钟）');
    expect(text).toContain('同城接驳 乙 → 丙  约 20 分钟');
    expect(text).toContain('到达 丁 12:00');
  });

  it('逐行文本只消费 DTO 字段', () => {
    const { journey, data } = sample();
    const view = buildJourneyView(journey, data);
    expect(journeyViewLineText(view.lines[0])).toBe(
      '甲 08:00 〔1站台〕 → 乙 10:00 〔2站台〕  G1（2小时0分钟）',
    );
    expect(journeyViewLineText(view.lines[1])).toBe('同城接驳 乙 → 丙  约 20 分钟');
    expect(journeyViewLineText(view.lines[2])).toBe('等待 30 分钟');
    expect(journeyViewLineText(view.lines[3])).toBe('丙 10:30 → 丁 12:00  D2（1小时30分钟）');
    expect(journeyViewLineText(view.lines[4])).toBe('到达 丁 12:00');
  });

  it('共享 golden fixture 与 TS 渲染器一致', () => {
    for (const headerCase of textCases.headers) {
      expect(journeyHeaderText(
        headerCase.input.durationText,
        headerCase.input.spanDays,
        headerCase.input.transferCount,
        headerCase.input.highSpeedLegs,
        headerCase.input.cityLegCount,
        headerCase.input.rideText,
      )).toBe(headerCase.expected);
    }

    for (const viewCase of textCases.views) {
      const view = viewCase.view as unknown as JourneyView;
      expect(view.lines.map(journeyViewLineText)).toEqual(viewCase.expectedLines);
      expect(view.tight ? journeyTightTransferText(view.tight) : null).toBe(
        viewCase.expectedTight,
      );
      expect(journeyViewText(view)).toBe(viewCase.expectedText);
      expect(journeyViewText(view, { index: true })).toBe(viewCase.expectedIndexedText);
    }
  });
});
