import type { TaskSpec } from './types'

const aliases = new Map([['endless', 'endless2'], ['heroexpedit', 'interstellar']])
const explorationGroup = 'reset_2day'
const explorationParts = ['interstellar', 'labyrinth']
const compatibilityTasks = new Set([
  'reset_daily', 'reset_2day', 'reset_3day', 'reset_weekly', 'reset_biweekly', 'reset_season',
  'act_weekly', 'act_biweekly', 'act_daily', 'act_perm', 'act_other',
])

export const isRetiredTask = (key: string) => key === 'guildrace'

export function withoutRetiredTasks(keys: Iterable<string>) {
  return [...keys].filter(key => !isRetiredTask(key))
}

const dailyDungeonGroups = [
  { name: '副本大厅', keys: ['stonedun', 'endless2', 'interstellar', 'primus', 'gemrealm', 'element', 'heaven', 'bossrealm', 'heavenruins'] },
  { name: '活动玩法', keys: ['festival', 'orderact', 'battlepass', 'labyrinth', 'trial', 'guildsecret', 'yanfu'] },
  { name: '战斗', keys: ['arena', 'crossarena', 'arenateam', 'arenamany', 'elitematch', 'crossladder', 'guildboss'] },
  { name: '资源', keys: ['hangji', 'mail', 'sign', 'goldtouch', 'friendenergy'] },
]

const weeklyActivityGroups = [
  { period: 'weekly', name: '每周', keys: ['reset_weekly', 'act_weekly', 'valentine', 'bossrealm', 'guildboss', 'yanfu'] },
  { period: '2day', name: '每2天', keys: ['reset_2day'] },
  { period: '3day', name: '每3天', keys: ['reset_3day'] },
  { period: 'biweekly', name: '每14天', keys: ['reset_biweekly'] },
  { period: 'season', name: '赛季', keys: ['reset_season'] },
  { period: 'event', name: '活动期', keys: [
    'festival', 'festivalclaim', 'battlepass', 'eliteclaim', 'actclaim', 'starup', 'orderact',
    'trial', 'primus', 'guildbox', 'guildsecret', 'heaven', 'yanfu', 'lucky', '7day', 'yueka',
    '7goal', '7goallev', 'vipgift', 'fund', 'ts', 'totem', 'wish', 'stargodup', 'gemrealm',
  ] },
]

const weeklySearchAliases = new Map([
  ['battlepass', '战令一键领'], ['eliteclaim', '精英赛领奖'], ['actclaim', '活动未领奖励'],
  ['starup', '升星计划'], ['guildbox', '公会战/副本/航海'], ['lucky', '幸运转盘'],
  ['7day', '七天登录'], ['yueka', '月卡奖励'], ['vipgift', '特权礼包'], ['fund', '基金奖励'],
  ['ts', '专属升星免费奖励'], ['wish', '星神降臨 星願召喚 星愿召唤'], ['gemrealm', '宝石秘境'],
])

export function weeklyActivityTasks(tasks: readonly TaskSpec[], period = '', query = '') {
  const byKey = new Map(tasks.map(task => [task.key, task]))
  const text = query.trim().toLocaleLowerCase()
  return weeklyActivityGroups.filter(group => !period || group.period === period).map(({ period, name, keys }) => ({
    period,
    name,
    tasks: keys.flatMap(key => {
      const task = byKey.get(key)
      return task && (!text || `${task.name} ${key} ${weeklySearchAliases.get(key) ?? ''}`.toLocaleLowerCase().includes(text)) ? [task] : []
    }),
  })).filter(group => group.tasks.length)
}

export function weeklyActivityKeys(groups: ReturnType<typeof weeklyActivityTasks>) {
  return [...new Set(groups.flatMap(group => group.tasks.map(task => task.key)))]
}

export function dailyDungeonTasks(tasks: readonly TaskSpec[]) {
  const byKey = new Map(tasks.map(task => [task.key, task]))
  return dailyDungeonGroups.map(({ name, keys }) => ({
    name,
    tasks: keys.flatMap(key => {
      const task = byKey.get(key)
      return task ? [task] : []
    }),
  })).filter(group => group.tasks.length)
}

export function filterTasks(tasks: TaskSpec[], query: string, category: string, selected: Set<string>, onlySelected = false, onlyDefault = false) {
  const text = query.trim().toLocaleLowerCase()
  return tasks.filter(task => (category === '全部' || task.category === category)
    && (!onlySelected || selected.has(task.key))
    && (!onlyDefault || task.selectedByDefault)
    && (!text || `${task.name} ${task.key} ${task.category} ${task.description}`.toLocaleLowerCase().includes(text)))
}

export function selectableTasks<T extends Pick<TaskSpec, 'key'>>(tasks: T[]) {
  return tasks.filter(task => !aliases.has(task.key))
}

export function canonicalTaskSelection(keys: Iterable<string>) {
  const selected = new Set([...keys].map(key => aliases.get(key) ?? key))
  if (selected.has(explorationGroup)) for (const key of explorationParts) selected.delete(key)
  return selected
}

export function changeTaskSelection(selected: Set<string>, key: string, checked: boolean) {
  const next = canonicalTaskSelection(selected)
  key = aliases.get(key) ?? key
  if (!checked) next.delete(key)
  else {
    if (explorationParts.includes(key)) next.delete(explorationGroup)
    next.add(key)
  }
  return canonicalTaskSelection(next)
}

export function bulkTaskKeys(tasks: TaskSpec[], selected: Set<string>) {
  return selectableTasks(tasks).filter(task => !isRetiredTask(task.key) && !compatibilityTasks.has(task.key)
    && !(selected.has(explorationGroup) && explorationParts.includes(task.key))).map(task => task.key)
}

export function toggleTaskSelection(selected: Set<string>, keys: readonly string[], checked: boolean) {
  const next = new Set(selected)
  for (const key of keys) {
    if (checked) next.add(key)
    else next.delete(key)
  }
  return canonicalTaskSelection(next)
}

export function invertTaskSelection(selected: Set<string>, keys: readonly string[]) {
  const next = new Set(selected)
  for (const key of keys) {
    if (!next.delete(key)) next.add(key)
  }
  return canonicalTaskSelection(next)
}

export function restoreSelection(tasks: TaskSpec[], raw: string | null): Set<string> {
  const defaults = () => canonicalTaskSelection(tasks.filter(task => task.selectedByDefault).map(task => task.key))
  if (raw === null) return defaults()
  try {
    const value: unknown = JSON.parse(raw)
    if (!Array.isArray(value) || value.some(key => typeof key !== 'string')) throw new Error('invalid selection')
    const known = new Set(tasks.map(task => task.key))
    return new Set([...canonicalTaskSelection(value)].filter(key => known.has(key)))
  } catch { return defaults() }
}
