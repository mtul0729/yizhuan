/** 12306 状态先读持久化仓库，过期后才重新联网。 */
import { afterEach, describe, expect, it } from 'bun:test';
import type { HttpRequest, HttpResponse } from '../src/bridge';
import { ServiceCalendar } from '../src/serviceCalendar';
import type { ServiceStatusRecord, ServiceStatusStore } from '../src/serviceStatus';
import { RunStatus } from '../src/types';
import { NodeBridge } from './nodeBridge';

class StatusBridge extends NodeBridge {
  calls = 0;
  flags: string[] = [];

  override async http(_request: HttpRequest): Promise<HttpResponse> {
    this.calls++;
    const flag = this.flags.length > 0 ? this.flags.shift() as string : '1';
    return {
      ok: true,
      status: 200,
      text: '{"running_list":[{"date":"20261207","flag":"' + flag + '"}]}',
    };
  }
}

class ConcurrencyBridge extends NodeBridge {
  active = 0;
  maxActive = 0;
  timeouts: number[] = [];

  override async http(request: HttpRequest): Promise<HttpResponse> {
    this.active++;
    this.maxActive = Math.max(this.maxActive, this.active);
    this.timeouts.push(request.timeoutMs);
    await new Promise((resolve) => setTimeout(resolve, 20));
    this.active--;
    return {
      ok: true,
      status: 200,
      text: '{"running_list":[{"date":"20261207","flag":"0"}]}',
    };
  }
}

class MemoryStatusStore implements ServiceStatusStore {
  records = new Map<string, ServiceStatusRecord>();
  revision = 1;

  async read(trainCode: string, serviceDate: string): Promise<ServiceStatusRecord | null> {
    const record = this.records.get(trainCode + '|' + serviceDate) || null;
    if (!record || (record.snapshotRevision || 0) !== this.revision) return null;
    return record;
  }

  async revisionOf(_serviceDate: string): Promise<number> {
    return this.revision;
  }

  async write(record: ServiceStatusRecord): Promise<void> {
    this.records.set(record.trainCode + '|' + record.serviceDate, {
      ...record,
      snapshotRevision: record.snapshotRevision ?? this.revision,
    });
  }
}

afterEach(() => {
  ServiceCalendar.clearCache();
});

describe('12306 开行状态持久化', () => {
  it('批量核验受并发与超时上限约束', async () => {
    const bridge = new ConcurrencyBridge();
    bridge.capabilities = { ...bridge.capabilities, canNetwork: true };
    const codes: string[] = [];
    for (let i = 1; i <= 12; i++) codes.push('G' + i);
    const stopped = await ServiceCalendar.findStopped(
      codes,
      new Date(2026, 11, 7),
      bridge,
      { concurrency: 3, timeoutMs: 1234 },
    );
    expect(stopped.size).toBe(12);
    expect(bridge.maxActive).toBeGreaterThan(1);
    expect(bridge.maxActive).toBeLessThanOrEqual(3);
    expect(new Set(bridge.timeouts)).toEqual(new Set([1234]));
  });

  it('新进程可从仓库读取，TTL 过期后重新核验并覆盖', async () => {
    const bridge = new StatusBridge();
    bridge.capabilities = { ...bridge.capabilities, canNetwork: true };
    const store = new MemoryStatusStore();
    const date = new Date(2026, 11, 7);
    let now = 1000;

    expect(await ServiceCalendar.check('G1', date, bridge, {
      store,
      now: () => now,
      ttlMs: 100,
    })).toBe(RunStatus.Running);
    expect(bridge.calls).toBe(1);
    expect(store.records.get('G1|2026-12-07')?.status).toBe(RunStatus.Running);

    ServiceCalendar.clearCache();
    expect(await ServiceCalendar.check('G1', date, bridge, {
      store,
      now: () => now,
      ttlMs: 100,
    })).toBe(RunStatus.Running);
    expect(bridge.calls).toBe(1);

    now += 101;
    bridge.flags.push('0');
    expect(await ServiceCalendar.check('G1', date, bridge, {
      store,
      now: () => now,
      ttlMs: 100,
    })).toBe(RunStatus.Stopped);
    expect(bridge.calls).toBe(2);
    expect(store.records.get('G1|2026-12-07')?.status).toBe(RunStatus.Stopped);
  });

  it('网络失败返回 Unknown 时写负缓存，短 TTL 内不重复请求', async () => {
    const bridge = new StatusBridge();
    bridge.capabilities = { ...bridge.capabilities, canNetwork: true };
    bridge.http = async () => ({ ok: false, status: 503, text: '' });
    const store = new MemoryStatusStore();
    let now = 1000;

    expect(await ServiceCalendar.check('G1', new Date(2026, 11, 7), bridge, {
      store,
      now: () => now,
    })).toBe(RunStatus.Unknown);
    expect(store.records.size).toBe(1);
    expect(store.records.get('G1|2026-12-07')?.status).toBe(RunStatus.Unknown);
    expect(store.records.get('G1|2026-12-07')?.attempts).toBe(1);

    expect(await ServiceCalendar.check('G1', new Date(2026, 11, 7), bridge, {
      store,
      now: () => now,
    })).toBe(RunStatus.Unknown);
    expect(store.records.get('G1|2026-12-07')?.attempts).toBe(1);

    now += 121000;
    expect(await ServiceCalendar.check('G1', new Date(2026, 11, 7), bridge, {
      store,
      now: () => now,
    })).toBe(RunStatus.Unknown);
    expect(store.records.get('G1|2026-12-07')?.attempts).toBe(2);
  });

  it('快照版本变化后进程内缓存也失效', async () => {
    const bridge = new StatusBridge();
    bridge.capabilities = { ...bridge.capabilities, canNetwork: true };
    const store = new MemoryStatusStore();
    const date = new Date(2026, 11, 7);
    const options = { store, now: () => 1000, ttlMs: 10000 };

    expect(await ServiceCalendar.check('G1', date, bridge, options)).toBe(RunStatus.Running);
    expect(bridge.calls).toBe(1);
    expect(await ServiceCalendar.check('G1', date, bridge, options)).toBe(RunStatus.Running);
    expect(bridge.calls).toBe(1);

    store.revision = 2;
    bridge.flags.push('0');
    expect(await ServiceCalendar.check('G1', date, bridge, options)).toBe(RunStatus.Stopped);
    expect(bridge.calls).toBe(2);
  });

  it('只有真正联网核验时才回调 onNetworkCheck', async () => {
    const bridge = new StatusBridge();
    bridge.capabilities = { ...bridge.capabilities, canNetwork: true };
    const store = new MemoryStatusStore();
    const date = new Date(2026, 11, 7);
    let checks = 0;
    const options = {
      store,
      now: () => 1000,
      ttlMs: 10000,
      onNetworkCheck: () => { checks++; },
    };

    expect(await ServiceCalendar.check('G1', date, bridge, options)).toBe(RunStatus.Running);
    expect(checks).toBe(1);
    expect(await ServiceCalendar.check('G1', date, bridge, options)).toBe(RunStatus.Running);
    expect(checks).toBe(1);
  });
});
