/**
 * 三端唯一平台端口。核心只能通过本接口访问文件 / 网络 / 系统能力。
 * 相比架构 3.2 节的最小签名，增加了 readBytes/writeBytes/makeDir/copyFile/
 * removePath/sleep：原版 C# 的一键更新需要解析 t*.dat / plat.dat / sch.dat
 * 二进制文件并做备份与临时目录验包，纯文本端口无法等价实现。
 */
export interface Capabilities {
  canNetwork: boolean;
  /**
   * 能否在应用内一键更新（下载/解压离线包并写数据目录）。
   * 浏览器静态版可以借服务端代理联网核验停运，但不能在页面里更新时刻表。
   * 未提供时按 canNetwork 处理，兼容旧宿主。
   */
  canUpdate?: boolean;
  canOpenFolder: boolean;
  canImportFile: boolean;
  platform: string;
}

export interface HttpRequest {
  url: string;
  method: string;
  body: string;
  headers: Record<string, string>;
  timeoutMs: number;
}

export interface HttpResponse {
  ok: boolean;
  status: number;
  text: string;
}

/** 外部离线包的来源配置；具体地址由宿主注入，核心不内置上游地址。 */
export interface LuLuTongSource {
  versionUrl: string;
  dataUrls: string[];
}

export interface PlatformBridge {
  capabilities: Capabilities;
  /** 可选：按需同步与更新所需的离线包来源。 */
  lulutongSource?: LuLuTongSource;
  /** 读取文本；实现方负责识别 UTF-8 BOM / UTF-16 / GBK。 */
  readText(path: string): Promise<string>;
  writeText(path: string, text: string, bom?: boolean): Promise<void>;
  readBytes(path: string): Promise<Uint8Array>;
  writeBytes(path: string, bytes: Uint8Array): Promise<void>;
  listDir(path: string): Promise<string[]>;
  exists(path: string): Promise<boolean>;
  makeDir(path: string): Promise<void>;
  copyFile(src: string, dest: string): Promise<void>;
  /** 删除文件或递归删除目录；不存在时静默返回。 */
  removePath(path: string): Promise<void>;
  http(req: HttpRequest): Promise<HttpResponse>;
  download(url: string, dest: string): Promise<void>;
  unzip(zip: string, dest: string): Promise<void>;
  openFolder(path: string): Promise<void>;
  clipboard(text: string): Promise<void>;
  storeGet(key: string): Promise<string>;
  storeSet(key: string, value: string): Promise<void>;
  /** 让出执行；核心不直接调用 setTimeout（时间分片由宿主适配器实现）。 */
  sleep(ms: number): Promise<void>;
}

/** 创建一个最小 HTTP 请求，避免各调用点重复默认值。 */
export function httpGet(url: string, timeoutMs: number = 9000): HttpRequest {
  return { url, method: 'GET', body: '', headers: {}, timeoutMs };
}

/** 创建 form-urlencoded POST 请求。 */
export function httpPost(url: string, body: string, timeoutMs: number = 9000): HttpRequest {
  return {
    url,
    method: 'POST',
    body,
    headers: {
      'Content-Type': 'application/x-www-form-urlencoded',
      'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122.0 Safari/537.36',
      'Referer': 'https://www.12306.cn/',
      'Accept': 'application/json, text/plain, */*',
    },
    timeoutMs,
  };
}
