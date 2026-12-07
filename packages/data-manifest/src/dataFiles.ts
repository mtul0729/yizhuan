/**
 * 数据文件清单：文件名的唯一来源。
 *
 * 角色描述文件在各运行时的用途，构建、开发服务器与更新器从这里派生，
 * 新增数据文件只需要在这张表里加一行。
 */

export const DATA_MANIFEST_FILE = '数据清单.json';

export type DataFileRole = 'generated' | 'bundled' | 'editable' | 'manifest';

/**
 * 数据来源。
 *
 * `manual` 是人工录入或独立核实；`public-knowledge` 是从公开知识整理；
 * `computed` 由其他数据文件计算或派生；`12306` / `lulutong` 是对应上游的
 * 派生数据。来源未知时不要猜成公开数据。
 */
export type DataFileSource =
  | 'manual'
  | 'public-knowledge'
  | 'computed'
  | '12306'
  | 'lulutong';

/**
 * 再分发边界。
 *
 * `public`：内容可随公开仓库发布；`source-required`：没有获得再分发许可，
 * 只能由用户导入或通过 `source.json` 获取。
 */
export type DataFileDistribution = 'public' | 'source-required';

export interface DataFileSpec {
  name: string;
  /** generated：更新器生成并由数据清单校验；bundled：随 Web 构建发布；editable：升级时保留用户版本；manifest：数据清单自身。 */
  roles: readonly DataFileRole[];
  source: DataFileSource;
  distribution: DataFileDistribution;
  /** 说明来源或公开边界；写给人看，不参与程序判断。 */
  note?: string;
  /** 可选文件：不存在时不阻止更新或构建。 */
  optional?: boolean;
}

export const DATA_FILES: readonly DataFileSpec[] = [
  {
    name: '列车时刻表.txt',
    roles: ['generated', 'bundled'],
    source: 'lulutong',
    distribution: 'source-required',
    note: '路路通离线时刻表为主，12306 当日车次清单补录临客。',
  },
  {
    name: '车次双编号.txt',
    roles: ['generated', 'bundled'],
    source: 'lulutong',
    distribution: 'source-required',
  },
  {
    name: '站台信息.txt',
    roles: ['generated', 'bundled'],
    source: 'lulutong',
    distribution: 'source-required',
  },
  {
    name: '车站补充.txt',
    roles: ['bundled'],
    source: 'manual',
    distribution: 'public',
    note: '时刻表当前没有、但应出现在联想里的车站；每行一个站名。',
    optional: true,
  },
  {
    name: '车站排除.txt',
    roles: ['bundled'],
    source: 'manual',
    distribution: 'public',
    note: '从联想和同城索引隐藏的站名；每行一个站名。',
    optional: true,
  },
  {
    name: '火车站经纬度.txt',
    roles: ['generated', 'bundled'],
    source: 'computed',
    distribution: 'source-required',
    note: '站点坐标整理或派生，具体上游未在公开仓库注明。',
  },
  {
    name: '同城车站.txt',
    roles: ['bundled'],
    source: 'computed',
    distribution: 'source-required',
    note: '完整表依赖站名表和经纬度计算；公开仓库只发布同城车站公开知识子集。',
  },
  {
    name: '同城车站-公开知识.txt',
    roles: ['bundled'],
    source: 'public-knowledge',
    distribution: 'public',
    note: '常见城市的公开同城站对和保守区间估算，不依赖上游站名表或经纬度。',
  },
  {
    name: '同城换乘时间.txt',
    roles: ['bundled'],
    source: '12306',
    distribution: 'source-required',
    note: '12306 queryLCtime 的 relay_time 转写。',
  },
  {
    name: '假同城车站.txt',
    roles: ['bundled'],
    source: 'manual',
    distribution: 'public',
    note: '人工排除的名字相似但不同城的站对。',
  },
  {
    name: '普速卧铺规则.txt',
    roles: ['bundled', 'editable'],
    source: 'manual',
    distribution: 'public',
    note: '人工维护的席别判定规则。',
  },
  {
    name: '手动停靠站.txt',
    roles: ['bundled', 'editable'],
    source: 'manual',
    distribution: 'public',
    note: '人工补录、12306 或离线库未显示的停靠站。',
  },
  {
    name: DATA_MANIFEST_FILE,
    roles: ['bundled', 'manifest'],
    source: 'computed',
    distribution: 'public',
    note: '生成文件的完整性清单，不含上游正文。',
  },
];

const DATA_FILE_BY_NAME = new Map(DATA_FILES.map((file) => [file.name, file]));

export function dataFileSpec(name: string): DataFileSpec | undefined {
  return DATA_FILE_BY_NAME.get(name);
}

export function isPublicDataFile(name: string): boolean {
  return dataFileSpec(name)?.distribution === 'public';
}

export function isSourceRequiredDataFile(name: string): boolean {
  return dataFileSpec(name)?.distribution === 'source-required';
}

function namesForRoles(roles: readonly DataFileRole[]): string[] {
  const names: string[] = [];
  for (let i = 0; i < DATA_FILES.length; i++) {
    const file = DATA_FILES[i];
    for (let j = 0; j < roles.length; j++) {
      if (file.roles.indexOf(roles[j]) >= 0) {
        names.push(file.name);
        break;
      }
    }
  }
  return names;
}

/** 更新器生成、并由数据清单校验的文件。 */
export const MANIFEST_DATA_FILES: readonly string[] = namesForRoles(['generated']);

/** Web 构建发布、浏览器桥接读取的内置文件。 */
export const BUNDLED_DATA_FILES: readonly string[] = namesForRoles(['bundled']);

/** 可随公开仓库、公开构建或公开 APK 分发的数据文件。 */
export const PUBLIC_DATA_FILES: readonly string[] = DATA_FILES
  .filter((file) => file.distribution === 'public')
  .map((file) => file.name);

/** 未获得再分发许可，只能由用户导入或按 `source.json` 获取的数据文件。 */
export const SOURCE_REQUIRED_DATA_FILES: readonly string[] = DATA_FILES
  .filter((file) => file.distribution === 'source-required')
  .map((file) => file.name);

/** 允许用户长期覆盖，升级内置数据时保留的文件。 */
export const USER_EDITABLE_DATA_FILES: readonly string[] = namesForRoles(['editable']);

/**
 * 部署时从仓库种子同步到可写数据目录的静态参考文件。
 *
 * 只取 `bundled` 里既不是生成物、也不是用户可编辑、也不是清单自身的文件：
 * 生成物由更新器重建，用户可编辑文件必须保留本机版本。
 */
export const SEED_SYNC_DATA_FILES: readonly string[] = namesForRoles(['bundled'])
  .filter(
    (name) =>
      isPublicDataFile(name) &&
      MANIFEST_DATA_FILES.indexOf(name) < 0 &&
      USER_EDITABLE_DATA_FILES.indexOf(name) < 0 &&
      name !== DATA_MANIFEST_FILE,
  );

/** 可选文件：缺失时构建与更新继续，存在时随内置数据发布。 */
export const OPTIONAL_DATA_FILES: readonly string[] = DATA_FILES
  .filter((file) => file.optional === true)
  .map((file) => file.name);

/** 更新完成后必须存在的文件：生成文件加数据清单本身。 */
export const UPDATE_REQUIRED_DATA_FILES: readonly string[] =
  namesForRoles(['generated', 'manifest']);
