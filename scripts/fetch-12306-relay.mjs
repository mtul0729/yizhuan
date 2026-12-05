#!/usr/bin/env bun
/**
 * 拉取 12306 官方「同城换乘时间」，生成 data/base/同城换乘时间.txt。
 *
 * 数据来源：
 *   POST https://kyfw.12306.cn/index/otn/index12306/queryLCtime
 *        trainDate=yyyyMMdd&from_station_telecode=XXX
 *   → data[].relay_time 即 12306 接续换乘使用的最小预留分钟数。
 *
 * 说明：
 *   - 只保留本站时刻表里存在的车站，未收录的站对直接丢弃；
 *   - 同站对（A→A）是「站内换乘」，不属于同城跨站，跳过；
 *   - 双向结果取较大值，保守优先；
 *   - 输出 UTF-8 BOM + CRLF + Tab，与其它数据文件一致。
 *
 * 用法：bun scripts/fetch-12306-relay.mjs [--limit N] [--quiet]
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');
const dataDir = path.join(root, 'data/base');
const stationFile = path.join(dataDir, '全国火车站列表.txt');
const outFile = path.join(dataDir, '同城换乘时间.txt');

const STATION_JS = 'https://kyfw.12306.cn/otn/resources/js/framework/station_name.js';
const RELAY_URL = 'https://kyfw.12306.cn/index/otn/index12306/queryLCtime';
const CONCURRENCY = 4;
const TIMEOUT_MS = 15000;
const RETRIES = 3;

const argv = process.argv.slice(2);
const limitArg = argv.indexOf('--limit');
const limit = limitArg >= 0 ? Number.parseInt(argv[limitArg + 1], 10) : 0;
const quiet = argv.includes('--quiet');

function log(text) {
  if (!quiet) process.stderr.write('[relay] ' + text + '\n');
}

function todayCompact() {
  const d = new Date();
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  return String(d.getFullYear()) + mm + dd;
}

function todayIso() {
  const d = new Date();
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  return String(d.getFullYear()) + '-' + mm + '-' + dd;
}

function readStationNames() {
  const text = fs.readFileSync(stationFile, 'utf8').replace(/^\uFEFF/, '');
  const names = [];
  const seen = new Set();
  for (const line of text.split(/\r?\n/)) {
    const name = line.trim();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    names.push(name);
  }
  return names;
}

async function fetchText(url, init) {
  let lastError = null;
  for (let attempt = 0; attempt < RETRIES; attempt++) {
    try {
      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), TIMEOUT_MS);
      const response = await fetch(url, { ...init, signal: controller.signal });
      clearTimeout(timer);
      if (!response.ok) throw new Error('HTTP ' + response.status);
      return await response.text();
    } catch (error) {
      lastError = error;
      await new Promise((resolve) => setTimeout(resolve, 300 * (attempt + 1)));
    }
  }
  throw lastError instanceof Error ? lastError : new Error(String(lastError));
}

async function loadTelecodes() {
  const text = await fetchText(STATION_JS, { headers: { 'User-Agent': 'Mozilla/5.0' } });
  const map = new Map();
  const entries = text.split('@');
  for (let i = 1; i < entries.length; i++) {
    const parts = entries[i].split('|');
    if (parts.length < 3) continue;
    const name = parts[1].trim();
    const code = parts[2].trim().toUpperCase();
    if (!name || code.length !== 3) continue;
    if (!map.has(name)) map.set(name, code);
  }
  return map;
}

async function queryRelay(telecode, trainDate) {
  const body = 'trainDate=' + trainDate + '&from_station_telecode=' + encodeURIComponent(telecode);
  const text = await fetchText(RELAY_URL, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/x-www-form-urlencoded; charset=UTF-8',
      'Origin': 'https://www.12306.cn',
      'Referer': 'https://www.12306.cn/index/',
      'User-Agent': 'Mozilla/5.0',
    },
    body,
  });
  let payload;
  try {
    payload = JSON.parse(text);
  } catch (_error) {
    return [];
  }
  return Array.isArray(payload.data) ? payload.data : [];
}

function pairKey(a, b) {
  return a <= b ? a + '\u0001' + b : b + '\u0001' + a;
}

async function main() {
  const trainDate = todayCompact();
  const generatedAt = todayIso();
  const names = readStationNames();
  log('本站车站 ' + names.length + ' 个，拉取 12306 电报码 ...');
  const telecodes = await loadTelecodes();
  log('12306 电报码 ' + telecodes.size + ' 条');

  const known = new Set(names);
  const codeToName = new Map();
  for (const name of names) {
    const code = telecodes.get(name);
    if (code && !codeToName.has(code)) codeToName.set(code, name);
  }
  let queue = Array.from(codeToName.keys());
  if (limit > 0) queue = queue.slice(0, limit);
  log('待查询车站 ' + queue.length + ' 个（并发 ' + CONCURRENCY + '）');

  const pairs = new Map();
  let done = 0;
  let failed = 0;

  async function worker() {
    for (;;) {
      const code = queue.shift();
      if (code === undefined) return;
      const fromName = codeToName.get(code);
      try {
        const rows = await queryRelay(code, trainDate);
        for (const row of rows) {
          const relay = Number(row.relay_time);
          const toCode = String(row.to_station_telecode || '').toUpperCase();
          const toName = codeToName.get(toCode);
          if (!toName || toName === fromName) continue;
          if (!known.has(toName)) continue;
          if (!Number.isFinite(relay) || relay <= 0) continue;
          const key = pairKey(fromName, toName);
          const prev = pairs.get(key);
          if (!prev || relay > prev.minutes) {
            pairs.set(key, {
              a: fromName <= toName ? fromName : toName,
              b: fromName <= toName ? toName : fromName,
              minutes: relay,
              start: String(row.start_date || ''),
              stop: String(row.stop_date || ''),
            });
          }
        }
      } catch (error) {
        failed++;
        log('查询失败 ' + fromName + '（' + code + '）：' + (error instanceof Error ? error.message : String(error)));
      }
      done++;
      if (done % 200 === 0) log('进度 ' + done + '/' + queue.length + ' 完成，站对 ' + pairs.size);
      await new Promise((resolve) => setTimeout(resolve, 40));
    }
  }

  const workers = [];
  for (let i = 0; i < CONCURRENCY; i++) workers.push(worker());
  await Promise.all(workers);

  const rows = Array.from(pairs.values()).sort((x, y) =>
    x.a === y.a ? (x.b < y.b ? -1 : 1) : (x.a < y.a ? -1 : 1));
  const lines = [
    '# 12306 官方同城换乘时间（queryLCtime → relay_time，单位：分钟）',
    '# 生成日期：' + generatedAt + '；仅包含本站时刻表中存在的车站。',
    '# 语义：跨站换乘的最小预留时间，已包含进出站与城市交通；同站换乘(A→A)不在此表。',
    '# 列：车站A\t车站B\t分钟\t起效日期\t失效日期',
  ];
  for (const row of rows) {
    lines.push([row.a, row.b, row.minutes, row.start, row.stop].join('\t'));
  }
  fs.writeFileSync(outFile, '\uFEFF' + lines.join('\r\n') + '\r\n', 'utf8');
  log('写入 ' + outFile);
  log('站对 ' + rows.length + '，失败 ' + failed + '，查询 ' + done);
}

main().catch((error) => {
  process.stderr.write('[relay] 失败：' + (error instanceof Error ? error.message : String(error)) + '\n');
  process.exitCode = 1;
});
