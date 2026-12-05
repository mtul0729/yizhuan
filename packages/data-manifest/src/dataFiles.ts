/**
 * 数据文件清单：文件名的唯一来源。
 *
 * 角色描述文件在各运行时的用途，构建、开发服务器与更新器从这里派生，
 * 新增数据文件只需要在这张表里加一行。
 */

export const DATA_MANIFEST_FILE = '数据清单.json';

export type DataFileRole = 'generated' | 'bundled' | 'editable' | 'manifest';

export interface DataFileSpec {
  name: string;
  /** generated：更新器生成并由数据清单校验；bundled：随 Web 构建发布；editable：升级时保留用户版本；manifest：数据清单自身。 */
  roles: readonly DataFileRole[];
  /** 可选文件：不存在时不阻止更新或构建。 */
  optional?: boolean;
}

export const DATA_FILES: readonly DataFileSpec[] = [
  { name: '列车时刻表.txt', roles: ['generated', 'bundled'] },
  { name: '车次双编号.txt', roles: ['generated', 'bundled'] },
  { name: '站台信息.txt', roles: ['generated', 'bundled'] },
  { name: '全国火车站列表.txt', roles: ['generated', 'bundled'] },
  { name: '火车站经纬度.txt', roles: ['generated', 'bundled'] },
  { name: '同城车站.txt', roles: ['bundled'] },
  { name: '同城换乘时间.txt', roles: ['bundled'] },
  { name: '假同城车站.txt', roles: ['bundled'] },
  { name: '普速卧铺规则.txt', roles: ['bundled', 'editable'] },
  { name: '手动停靠站.txt', roles: ['bundled', 'editable'] },
  { name: DATA_MANIFEST_FILE, roles: ['bundled', 'manifest'] },
];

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
