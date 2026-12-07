#!/usr/bin/env bun
/**
 * 读取当前站全集：时刻表站 + 车站补充，再去掉车站排除。
 *
 * 经纬度只给已知站补属性，不能用来扩大站全集。
 */
import fs from 'node:fs';
import path from 'node:path';

function readLines(file) {
  return fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, '').split(/\r?\n/);
}

function readOptional(file) {
  try {
    return readLines(file);
  } catch (error) {
    if (error.code === 'ENOENT') return [];
    throw error;
  }
}

function namesFromFile(lines) {
  const names = [];
  for (const line of lines) {
    const name = line.split('\t')[0].trim();
    if (!name || name.startsWith('#')) continue;
    names.push(name);
  }
  return names;
}

export function readStationUniverse(dataDir) {
  const names = [];
  const seen = new Set();
  const add = (name) => {
    if (!name || seen.has(name)) return;
    seen.add(name);
    names.push(name);
  };

  for (const line of readLines(path.join(dataDir, '列车时刻表.txt'))) {
    const parts = line.split('\t');
    if (parts.length < 3) continue;
    add(parts[0].trim());
  }
  for (const name of namesFromFile(readOptional(path.join(dataDir, '车站补充.txt')))) {
    add(name);
  }

  const excluded = new Set(namesFromFile(readOptional(path.join(dataDir, '车站排除.txt'))));
  return names.filter((name) => !excluded.has(name));
}
