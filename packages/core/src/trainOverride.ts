/**
 * 按车次覆盖：单趟补全或校正的结果以文本块保存，读取整日正文时合并。
 *
 * 覆盖块沿用快照正文格式（可选 `@cancelled` / `@train_no`，车次行，
 * 逐站行），因此合并后不需要第二套解析器。合并只替换同车次块，或把
 * 缺失车次追加到末尾；整日正文的 revision 与逐车状态不受影响。
 */
import { ServiceCalendar } from './serviceCalendar';

const TRAIN_CODE_RE = /^[A-Za-z][A-Za-z0-9]*(?:\/[A-Za-z0-9]+)*$/;
const NUMBER_ONLY_RE = /^\d{1,5}$/;

export interface TrainOverrideLike {
  trainCode: string;
  text: string;
}

interface TrainBlock {
  code: string;
  start: number;
  end: number;
}

/** 覆盖块与整日正文使用同一套换行：去掉 BOM、统一 LF、去掉首尾空行。 */
export function normalizeTrainBlock(text: string): string {
  const lines = text
    .replace(/^\uFEFF/, '')
    .replace(/\r\n?/g, '\n')
    .split('\n');
  while (lines.length > 0 && lines[0].trim() === '') lines.shift();
  while (lines.length > 0 && lines[lines.length - 1].trim() === '') lines.pop();
  return lines.join('\n');
}

export function isTrainCodeLine(line: string): boolean {
  const text = line.trim();
  if (!text || text.length > 24) return false;
  if (text.indexOf('：') >= 0 || text.indexOf('，') >= 0 || text.indexOf('。') >= 0) {
    return false;
  }
  return NUMBER_ONLY_RE.test(text) || TRAIN_CODE_RE.test(text);
}

function isMetadataLine(line: string): boolean {
  const text = line.trim();
  if (text === '@cancelled') return true;
  return /^@train_no(?:[=:：\s]|$)/.test(text);
}

/** 车次块：元数据行 + 车次行 + 停站行；`end` 不含下一块。 */
function scanBlocks(lines: string[]): TrainBlock[] {
  const blocks: TrainBlock[] = [];
  for (let i = 0; i < lines.length; i++) {
    if (!isTrainCodeLine(lines[i])) continue;
    let start = i;
    while (start > 0 && isMetadataLine(lines[start - 1])) start--;
    blocks.push({
      code: ServiceCalendar.baseCode(lines[i]),
      start,
      end: lines.length,
    });
  }
  for (let i = 0; i < blocks.length - 1; i++) blocks[i].end = blocks[i + 1].start;
  return blocks;
}

function trimBlockEnd(lines: string[], block: TrainBlock): number {
  let end = block.end;
  while (end > block.start && lines[end - 1].trim() === '') end--;
  return end;
}

/**
 * 把覆盖块合并进整日正文。同车次替换原块，缺失车次追加到末尾；
 * 空白或重复车次的覆盖会被忽略（后者以最后一条为准）。
 */
export function applyTrainOverrides(
  text: string,
  overrides: readonly TrainOverrideLike[],
): string {
  if (overrides.length === 0) return text;
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  const blocks = scanBlocks(lines);
  const byCode = new Map<string, TrainBlock>();
  for (let i = 0; i < blocks.length; i++) byCode.set(blocks[i].code, blocks[i]);

  const patches = new Map<string, string[]>();
  for (let i = 0; i < overrides.length; i++) {
    const code = ServiceCalendar.baseCode(overrides[i].trainCode || '');
    const block = normalizeTrainBlock(overrides[i].text);
    if (!code || !block) continue;
    patches.set(code, block.split('\n'));
  }
  if (patches.size === 0) return text;

  const output: string[] = [];
  const consumed = new Set<string>();
  let cursor = 0;
  const ordered = blocks.slice().sort((a, b) => a.start - b.start);
  for (let i = 0; i < ordered.length; i++) {
    const block = ordered[i];
    if (block.start < cursor) continue;
    const replacement = patches.get(block.code);
    if (!replacement) continue;
    const end = trimBlockEnd(lines, block);
    for (let k = cursor; k < block.start; k++) output.push(lines[k]);
    for (let k = 0; k < replacement.length; k++) output.push(replacement[k]);
    cursor = end;
    consumed.add(block.code);
  }
  for (let k = cursor; k < lines.length; k++) output.push(lines[k]);

  const appended: string[] = [];
  patches.forEach((replacement, code) => {
    if (consumed.has(code)) return;
    appended.push(...replacement);
  });
  if (appended.length > 0) {
    while (output.length > 0 && output[output.length - 1].trim() === '') output.pop();
    output.push(...appended, '');
  }
  return output.join('\n');
}

/** 取出某车次的覆盖块（含元数据行）；没有则返回 null。 */
export function readTrainBlock(text: string, trainCode: string): string | null {
  const code = ServiceCalendar.baseCode(trainCode || '');
  if (!code) return null;
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  const blocks = scanBlocks(lines);
  for (let i = 0; i < blocks.length; i++) {
    if (blocks[i].code !== code) continue;
    return lines
      .slice(blocks[i].start, trimBlockEnd(lines, blocks[i]))
      .join('\n');
  }
  return null;
}

export interface TrainStopLine {
  station: string;
  arr: string;
  dep: string;
}

/** 解析车次块或 `站名\t到\t发` 行；忽略元数据、车次行与不足三列的行。 */
export function parseTrainStopLines(lines: readonly string[]): TrainStopLine[] {
  const stops: TrainStopLine[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (!line || line.indexOf('\t') < 0) continue;
    const parts = line.replace(/\r$/, '').split('\t');
    if (parts.length < 3) continue;
    const station = parts[0].trim();
    const arr = parts[1].trim();
    const dep = parts[2].trim();
    if (!station || !arr || !dep) continue;
    stops.push({ station, arr, dep });
  }
  return stops;
}

export function parseTrainBlockStops(block: string): TrainStopLine[] {
  return parseTrainStopLines(block.split('\n'));
}
