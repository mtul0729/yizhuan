/** 平台只需提供设置和数据清单用到的文件读写能力。 */
export interface PlatformBridge {
  /** 读取文本；实现方负责识别 UTF-8 BOM / UTF-16 / GBK。 */
  readText(path: string): Promise<string>;
  writeText(path: string, text: string, bom?: boolean): Promise<void>;
  exists(path: string): Promise<boolean>;
}
