#!/usr/bin/env bun
/**
 * 显式联网检查 12306 在线接口是否仍符合 test/fixtures/12306 的契约。
 * 普通测试和 CI 不运行本脚本；它只输出字段路径与类型，不输出 Cookie。
 */
import { formatContractReport, runOnlineContract } from '../server/online/contract';
import { isIsoDate } from '../server/online/types';

interface Args {
  train?: string;
  date?: string;
  from?: string;
  to?: string;
  timeoutMs?: number;
  json: boolean;
}

function parseArgs(argv: string[]): Args {
  const args: Args = { json: false };
  for (let index = 0; index < argv.length; index++) {
    const flag = argv[index];
    const value = argv[index + 1];
    switch (flag) {
      case '--train':
        args.train = value;
        index++;
        break;
      case '--date':
        args.date = value;
        index++;
        break;
      case '--from':
        args.from = value;
        index++;
        break;
      case '--to':
        args.to = value;
        index++;
        break;
      case '--timeout-ms':
        args.timeoutMs = Number(value);
        index++;
        break;
      case '--json':
        args.json = true;
        break;
      case '--help':
      case '-h':
        printHelp();
        process.exit(0);
      default:
        throw new Error('未知参数：' + flag);
    }
  }
  if (args.date && !isIsoDate(args.date)) {
    throw new Error('--date 需要 YYYY-MM-DD');
  }
  if (args.timeoutMs !== undefined && !(args.timeoutMs > 0)) {
    throw new Error('--timeout-ms 需要正数');
  }
  return args;
}

function printHelp(): void {
  process.stdout.write(`用法：bun run check:online-contract [选项]

联网检查 12306 站名表、余票初始化、余票字段与正晚点响应形态。
需要显式运行；bun test 只回放样本，不联网。

  --train <车次>       默认 G531
  --date <YYYY-MM-DD>  默认五天后
  --from <站名>        默认 北京南
  --to <站名>          默认 上海虹桥
  --timeout-ms <毫秒>  单次请求超时，默认 12000
  --json               输出结构化报告
`);
}

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2));
  const report = await runOnlineContract(args);
  if (args.json) {
    process.stdout.write(JSON.stringify(report, null, 2) + '\n');
  } else {
    process.stdout.write(formatContractReport(report));
  }
  if (!report.ok) process.exitCode = 1;
}

main().catch((error: unknown) => {
  process.stderr.write(
    '契约检查失败：' + (error instanceof Error ? error.message : String(error)) + '\n',
  );
  process.exitCode = 1;
});
