export interface CareField { path: string; label: string; kind: 'bool' | 'int' | 'number' | 'clock' | 'text' | 'names' | 'ids' | 'tiers' | 'choice'; min?: number; max?: number; options?: { value: string; label: string }[] }
const bool = (path: string, label: string): CareField => ({ path, label, kind: 'bool' })
const int = (path: string, label: string, min: number, max: number): CareField => ({ path, label, kind: 'int', min, max })
export const careSections: { key: string; title: string; fields: CareField[] }[] = [
  { key: 'daily', title: '日常补做', fields: [bool('daily.enabled', '日常补做'), { path: 'daily.time', label: '每日执行时间', kind: 'clock' }, bool('daily.catch_up', '错过时间后补做'), int('daily.retry_min', '补做间隔（分钟）', 1, 1440), int('daily.max_retries', '最多补做轮数', 0, 10)] },
  { key: 'dispatch', title: '挂机与派遣', fields: [bool('dispatch.idle_enabled', '自动领取挂机奖励'), int('dispatch.idle_headroom', '情报预留空间', 0, 100000), bool('dispatch.enabled', '自动派遣'), int('dispatch.interval_min', '检查间隔（分钟）', 1, 1440), bool('dispatch.diamond_refresh', '用钻石刷新钻石订单'), bool('dispatch.unlimited', '派遣钻刷无上限'), int('dispatch.cycle_gold', '单轮钻刷上限', 0, 100000), int('dispatch.day_gold', '每日钻刷上限', 0, 100000), int('dispatch.max_orders', '每轮最多派单', 0, 100), int('dispatch.max_refresh', '每轮最多刷新', 0, 1000)] },
  { key: 'goldtouch', title: '自动点金', fields: [bool('goldtouch.enabled', '自动点金'), int('goldtouch.interval_min', '检查间隔（分钟）', 1, 1440)] },
  { key: 'exploration', title: '探索', fields: [bool('exploration.enabled', '自动探索'), { path: 'exploration.time', label: '每日起始时间', kind: 'clock' }, int('exploration.interval_min', '检查间隔（分钟）', 1, 1440), bool('exploration.interstellar', '星际开拓'), bool('exploration.labyrinth', '陨落迷宫'), int('exploration.max_rooms', '迷宫房间上限', 1, 5000)] },
  { key: 'gem', title: '宝石秘境', fields: [
    bool('gem.enabled', '自动宝石秘境'), int('gem.interval_min', '检查间隔（分钟）', 1, 1440), { path: 'gem.tiers', label: '补位等级', kind: 'tiers' },
    bool('gem.allow_players', '允许抢占玩家'), bool('gem.empty_first', '空位优先'), bool('gem.players_first', '玩家优先'), bool('gem.optimize_team', '自动优化队伍'),
    { path: 'gem.policy', label: '抢占规范', kind: 'choice', options: [{ value: 'normal', label: '普通' }, { value: 'prefer_blacklist', label: '优先黑名单' }, { value: 'only_blacklist', label: '仅黑名单' }] },
    { path: 'gem.sort_by', label: '目标排序', kind: 'choice', options: [{ value: 'power', label: '战力' }, { value: 'income', label: '收益' }] },
    int('gem.power_percent', '相对战力上限（%）', 0, 1000), int('gem.max_power', '绝对战力上限', 0, 4294967295), int('gem.min_left_min', '剩余占领时间下限（分钟）', 0, 480), int('gem.max_left_min', '剩余占领时间上限（分钟）', 0, 480),
    { path: 'gem.white_names', label: '不抢的角色名', kind: 'names' }, { path: 'gem.white_rids', label: '不抢的角色 ID', kind: 'ids' },
    { path: 'gem.black_names', label: '优先抢的角色名', kind: 'names' }, { path: 'gem.black_rids', label: '优先抢的角色 ID', kind: 'ids' },
    bool('gem.assassinate', '专杀模式'), { path: 'gem.target_name', label: '专杀目标名字', kind: 'text' }, int('gem.target_rid', '专杀目标 ID', 0, 4294967295), { path: 'gem.cutoff_hours', label: '专杀截止（小时）', kind: 'number', min: 0.01, max: 24 },
  ] },
  { key: 'spending', title: '钻石预算', fields: [
    int('spending.day_limit', '单号每日总预算', 0, 10000000), int('spending.reserve', '最低保留钻石', 0, 10000000),
    ...Object.entries({ dispatch: '派遣刷新', tower: '通天塔', guildboss: '公会 Boss', labyrinth: '陨落迷宫猜拳', pass: '初级战令', merchant: '商店购买', other: '其他付费操作', stargod: '星神副本', quickbattle: '快速作战' }).map(([key, label]) => int(`spending.categories.${key}`, `${label}每日额度`, 0, 10000000)),
  ] },
  { key: 'monitor', title: '状态检查', fields: [bool('monitor.adaptive', '自适应检查间隔'), int('monitor.max_interval_min', '最长检查间隔（分钟）', 1, 1440)] },
]
export function readCare(value: Record<string, unknown>, path: string): unknown {
  let result: unknown = value
  for (const key of path.split('.')) result = result && typeof result === 'object' ? (result as Record<string, unknown>)[key] : undefined
  return result
}
export function writeCare(value: Record<string, unknown>, path: string, next: unknown) {
  const keys = path.split('.'); let row = value
  for (const key of keys.slice(0, -1)) row = row[key] as Record<string, unknown>
  row[keys.at(-1)!] = next
}
