#!/usr/bin/env bun
/** 列车中转查询命令行：查询命令交给 Rust 二进制，TS 负责数据管理命令。 */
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
import { runHubs } from './queryCommands';
import { RUST_COMMANDS, runRust } from './rustProxy';
import { runSnapshots } from './snapshots';

async function run(argv: string[]): Promise<void> {
  if (versionRequested(argv)) {
    process.stdout.write(VERSION + '\n');
    return;
  }
  const command = firstPositional(argv);
  if (command && RUST_COMMANDS.has(command)) {
    process.exitCode = runRust(argv);
    return;
  }
  const args = parseArgv(argv);
  if (args.command === 'help') {
    const topic = args.positionals[0];
    if (topic && RUST_COMMANDS.has(topic)) {
      process.exitCode = runRust([topic, '--help']);
      return;
    }
    printHelp(topic);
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
      throw new UsageError('未知命令：' + args.command + '。运行 yizhuan --help 查看用法。');
  }
}

function firstPositional(argv: string[]): string | undefined {
  return argv.find((arg) => !arg.startsWith('-'));
}

function versionRequested(argv: string[]): boolean {
  for (const arg of argv) {
    if (arg === '--') return false;
    if (arg === '--version' || arg === '-V') return true;
  }
  return false;
}

const wantsJson = process.argv.includes('--json');
run(process.argv.slice(2)).catch((error: unknown) => {
  const message = error instanceof Error ? error.message : String(error);
  if (wantsJson) writeJson({ ok: false, error: message });
  else process.stderr.write('错误：' + message + '\n');
  process.exitCode = error instanceof UsageError ? 2 : 1;
});
