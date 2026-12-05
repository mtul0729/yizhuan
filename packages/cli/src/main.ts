#!/usr/bin/env bun
/** 列车中转查询命令行：一次调用完成一次查询，适合脚本与定时任务。 */
import {
  UsageError,
  has,
  parseArgv,
} from './args';
import { VERSION, writeJson } from './cliSupport';
import {
  runDataCheck,
  runProvenance,
  runUpdateCommand,
} from './dataCommands';
import { printHelp } from './help';
import { runOnline } from './onlineCommand';
import {
  runHubs,
  runInfo,
  runStations,
  runStops,
} from './queryCommands';
import { runSearch } from './searchCommand';
import { runSnapshots } from './snapshots';

async function run(argv: string[]): Promise<void> {
  const args = parseArgv(argv);
  if (has(args, 'version')) {
    process.stdout.write(VERSION + '\n');
    return;
  }
  if (args.command === 'help') {
    printHelp(args.positionals[0]);
    return;
  }
  if (!args.command) {
    printHelp();
    return;
  }
  if (has(args, 'help')) {
    printHelp(args.command);
    return;
  }

  switch (args.command) {
    case 'search':
      await runSearch(args);
      return;
    case 'stations':
      await runStations(args);
      return;
    case 'info':
      await runInfo(args);
      return;
    case 'stops':
      await runStops(args);
      return;
    case 'hubs':
      await runHubs(args);
      return;
    case 'update':
      await runUpdateCommand(args);
      return;
    case 'snapshots':
      await runSnapshots(args);
      return;
    case 'provenance':
      await runProvenance(args);
      return;
    case 'data-check':
      await runDataCheck(args);
      return;
    case 'online':
      await runOnline(args);
      return;
    default:
      throw new UsageError('未知命令：' + args.command + '。运行 train-transfer --help 查看用法。');
  }
}

const wantsJson = process.argv.includes('--json');
run(process.argv.slice(2)).catch((error: unknown) => {
  const message = error instanceof Error ? error.message : String(error);
  if (wantsJson) writeJson({ ok: false, error: message });
  else process.stderr.write('错误：' + message + '\n');
  process.exitCode = error instanceof UsageError ? 2 : 1;
});
