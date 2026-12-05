/** 用真实 HTTP 搜索跑一遍出行场景，输出耗时、结果数与首条方案。 */
import { readFile } from 'node:fs/promises';

interface Scenario {
  id: string;
  intent: string;
  from: string;
  to: string;
  fromCandidates?: string[];
  toCandidates?: string[];
  mode?: 'normal' | 'multi' | 'split';
  travelDate: string;
  options: Record<string, unknown>;
  expect: string;
  expectCandidates?: boolean;
}

interface ScenarioFile {
  baseUrl: string;
  scenarios: Scenario[];
}

interface SearchResult {
  journeys?: unknown[];
  text?: string;
  truncated?: boolean;
  networkNotice?: string;
  staleNotice?: string;
  discoveryNotice?: string;
}

interface CityInfo {
  name: string;
  stations: string[];
}

interface MetaResult {
  data?: { cities?: CityInfo[] };
}

const root = new URL('..', import.meta.url).pathname;
const args = process.argv.slice(2);
const only = args.includes('--only')
  ? args[args.indexOf('--only') + 1]
  : '';
const baseArg = args.includes('--base')
  ? args[args.indexOf('--base') + 1]
  : '';

const file = JSON.parse(
  await readFile(root + 'docs/scenarios/rail-travel-scenarios.json', 'utf8'),
) as ScenarioFile;
const baseUrl = baseArg || file.baseUrl;

let cities: CityInfo[] = [];
try {
  const response = await fetch(baseUrl + '/api/meta', {
    signal: AbortSignal.timeout(10_000),
  });
  if (response.ok) {
    cities = ((await response.json()) as MetaResult).data?.cities || [];
  }
} catch {
  // 连不上服务时保留原始站名，交给搜索接口报错。
}

/** 与 Web 选择城市一致：城市名取同城组第一个车站。 */
function resolveEndpoint(name: string): string {
  const city = cities.find((item) => item.name === name);
  return city?.stations[0] || name;
}

function resolveCandidate(name: string): string {
  return cities.some((item) => item.name === name) ? name : resolveEndpoint(name);
}

function firstPlan(text: string): string {
  const lines = text.split('\n');
  const start = lines.findIndex((line) => line.startsWith('1）'));
  if (start < 0) return '（无方案）';
  return lines.slice(start, start + 5).join('\n');
}

let failures = 0;
for (const scenario of file.scenarios) {
  if (only && scenario.id !== only) continue;
  const body = {
    from: resolveEndpoint(scenario.from),
    to: resolveEndpoint(scenario.to),
    ...(scenario.fromCandidates
      ? { originCandidates: scenario.fromCandidates.map(resolveCandidate) }
      : {}),
    ...(scenario.toCandidates
      ? { destinationCandidates: scenario.toCandidates.map(resolveCandidate) }
      : {}),
    options: scenario.options,
    mode: scenario.mode || 'normal',
    slack: 0,
    travelDate: scenario.travelDate,
    profile: 'desktop',
  };
  const started = performance.now();
  let status = 0;
  let result: SearchResult = {};
  let error = '';
  try {
    const response = await fetch(baseUrl + '/api/search', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(240_000),
    });
    status = response.status;
    result = (await response.json()) as SearchResult;
  } catch (cause) {
    error = String(cause);
  }
  const ms = Math.round(performance.now() - started);
  const count = result.journeys?.length ?? 0;
  if (status !== 200 || error) failures++;
  const planText = (result.text || '').slice(
    Math.max(0, (result.text || '').indexOf('1）')),
  );
  const candidateNames = [
    ...(scenario.fromCandidates || []),
    ...(scenario.toCandidates || []),
  ];
  const missing = scenario.expectCandidates
    ? candidateNames.filter((name) => !planText.includes(name))
    : [];
  if (missing.length > 0) failures++;
  process.stdout.write(
    '\n=== ' + scenario.id + ' ' + scenario.intent + '\n' +
    '状态 ' + status + '  耗时 ' + ms + 'ms  方案 ' + count +
    (result.truncated ? '  已截断' : '') +
    (missing.length > 0 ? '  缺少候选 ' + missing.join(' / ') : '') +
    (error ? '  错误 ' + error : '') + '\n' +
    firstPlan(result.text || '') + '\n',
  );
}

process.exit(failures > 0 ? 1 : 0);
