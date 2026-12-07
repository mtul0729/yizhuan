import { describe, expect, it } from 'bun:test';
import type { JourneyLegLine, JourneyView } from '../web/present/journeyText';
import { journeyViewText } from '../web/present/journeyText';

function leg(
  trainCode: string,
  fromStation: string,
  toStation: string,
  departMinutes: number,
): JourneyLegLine {
  return {
    kind: 'leg',
    trainCode,
    serviceDate: '2026-12-06',
    fromStation,
    toStation,
    departMinutes,
    arriveMinutes: departMinutes + 120,
    departText: '23:00',
    arriveText: '01:00',
    durationMinutes: 120,
    durationText: '2小时0分钟',
    fromPlatform: '',
    toPlatform: '',
  };
}

function view(legs: JourneyLegLine[]): JourneyView {
  const firstDep = legs[0].departMinutes;
  const arrival = legs[legs.length - 1].arriveMinutes;
  return {
    index: 1,
    signature: 'T1',
    header: {
      text: '全程 2小时0分钟，换乘 0 次',
      durationMinutes: arrival - firstDep,
      durationText: '2小时0分钟',
      spanDays: 0,
      transferCount: Math.max(0, legs.length - 1),
      highSpeedLegs: legs.length,
      cityLegCount: 0,
      rideMinutes: arrival - firstDep,
      rideText: '2小时0分钟',
    },
    lines: legs,
    firstDep,
    arrival,
    departText: '23:00',
    arriveText: '01:00',
    durationMinutes: arrival - firstDep,
    transferCount: Math.max(0, legs.length - 1),
    highSpeedLegs: legs.length,
    tight: null,
  };
}

describe('journeyViewText', () => {
  it('writes the query travel date', () => {
    const text = journeyViewText(view([leg('V229', '茂名', '肇庆', 821)]), {
      travelDate: '2026-12-10',
    });

    expect(text).toContain('乘车日期：2026-12-10');
    expect(text).toContain('V229');
    expect(text).not.toContain('乘车日 2026');
  });

  it('labels every leg with its own date when the plan crosses midnight', () => {
    const text = journeyViewText(
      view([
        leg('G1', '北京南', '上海虹桥', 1_380),
        leg('G2', '上海虹桥', '杭州东', 1_500),
      ]),
      { travelDate: '2026-12-10' },
    );

    expect(text).toContain('乘车日期：2026-12-10');
    expect(text).toContain('〔乘车日 2026-12-10〕');
    expect(text).toContain('〔乘车日 2026-12-11〕');
  });

  it('stays date-free when the caller does not know the travel date', () => {
    const text = journeyViewText(view([leg('G1', '北京南', '上海虹桥', 480)]));

    expect(text).not.toContain('乘车日期');
    expect(text).not.toContain('〔乘车日');
  });
});
