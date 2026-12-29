import { describe, expect, it } from 'vitest'
import catalog from '../data/tasks.json'
import { bulkTaskKeys, canonicalTaskSelection, changeTaskSelection, filterTasks, invertTaskSelection, restoreSelection, selectableTasks, toggleTaskSelection, weeklyActivityKeys, weeklyActivityTasks } from './workspace'
import type { TaskSpec } from './types'

const tasks: TaskSpec[] = [
  { key: 'mail', name: '邮件', category: '资源', description: '领取邮件奖励', selectedByDefault: true },
  { key: 'labyrinth', name: '陨落迷宫', category: '探索', description: '探索地图', selectedByDefault: false },
]

describe('workspace selection', () => {
  it('filters by category, search and selected keys together', () => {
    expect(filterTasks(tasks, '邮件', '资源', new Set(['mail']), true)).toEqual([tasks[0]])
    expect(filterTasks(tasks, '地图', '全部', new Set())).toEqual([tasks[1]])
    expect(filterTasks(tasks, '', '探索', new Set(['mail']), true)).toEqual([])
    expect(filterTasks(tasks, ' LABYRINTH ', '全部', new Set())).toEqual([tasks[1]])
    expect(filterTasks(tasks, '探索', '全部', new Set())).toEqual([tasks[1]])
  })
  it('filters by catalog defaults independently of current selections', () => {
    const selected = new Set(['labyrinth'])
    expect(filterTasks(tasks, '', '全部', selected, false, true)).toEqual([tasks[0]])
    expect(filterTasks(tasks, '', '全部', selected, true, true)).toEqual([])
    expect([...selected]).toEqual(['labyrinth'])
  })
  it('keeps deliberate empty selection, rejects corrupt storage, removes stale keys', () => {
    expect([...restoreSelection(tasks, null)]).toEqual(['mail'])
    expect([...restoreSelection(tasks, '[]')]).toEqual([])
    expect([...restoreSelection(tasks, '["labyrinth","retired"]')]).toEqual(['labyrinth'])
    expect([...restoreSelection(tasks, '[42]')]).toEqual(['mail'])
  })
  it('uses only compatible ordinary keys on whole-catalog selection and preserves already selected compatibility tasks', () => {
    const selected = new Set(['reset_2day', 'reset_daily', 'act_weekly', 'mail'])
    const added = bulkTaskKeys(catalog, selected)
    expect(added).toContain('endless2')
    expect(added).not.toContain('endless')
    for (const key of ['reset_2day', 'reset_daily', 'act_weekly', 'interstellar', 'labyrinth']) expect(added).not.toContain(key)
    const all = toggleTaskSelection(selected, added, true)
    expect([...all]).toEqual([...canonicalTaskSelection(all)])
    const cleared = toggleTaskSelection(all, bulkTaskKeys(catalog, new Set()), false)
    expect([...cleared]).toEqual(['reset_2day', 'reset_daily', 'act_weekly'])
    expect([...invertTaskSelection(selected, ['mail', 'sign'])]).toEqual(['reset_2day', 'reset_daily', 'act_weekly', 'sign'])
    const ordinary = bulkTaskKeys(catalog, new Set())
    expect(ordinary).toContain('interstellar')
    expect(ordinary).toContain('labyrinth')
    expect(ordinary).not.toContain('guildrace')
    expect(selectableTasks(catalog).filter(task => task.key.startsWith('endless')).map(task => task.key)).toEqual(['endless2'])
  })
  it('switches between explicit grouped and separate exploration without changing the other selections', () => {
    const grouped = changeTaskSelection(new Set(['mail', 'labyrinth', 'interstellar']), 'reset_2day', true)
    expect([...grouped]).toEqual(['mail', 'reset_2day'])
    expect([...changeTaskSelection(grouped, 'labyrinth', true)]).toEqual(['mail', 'labyrinth'])
    expect([...restoreSelection(catalog, '["endless","reset_2day","heroexpedit","labyrinth","constructor"]')]).toEqual(['endless2','reset_2day'])
  })
})

describe('weekly activity groups', () => {
  it('keeps original periods and order while executing overlapping tasks only once', () => {
    const groups = weeklyActivityTasks(catalog)
    expect(groups.map(group => group.period)).toEqual(['weekly', '2day', '3day', 'biweekly', 'season', 'event'])
    expect(groups.map(group => group.tasks.length)).toEqual([6, 1, 1, 1, 1, 25])
    expect(groups.filter(group => group.tasks.some(task => task.key === 'yanfu')).map(group => group.period)).toEqual(['weekly', 'event'])
    const keys = weeklyActivityKeys(groups)
    expect(keys).toHaveLength(34)
    expect(keys.slice(0, 10)).toEqual([
      'reset_weekly', 'act_weekly', 'valentine', 'bossrealm', 'guildboss', 'yanfu',
      'reset_2day', 'reset_3day', 'reset_biweekly', 'reset_season',
    ])
    expect(keys.filter(key => key === 'yanfu')).toEqual(['yanfu'])
  })

  it('scopes execution to visible activity keys and searches old labels or keys', () => {
    expect(weeklyActivityKeys(weeklyActivityTasks(catalog, 'event', ' YANFU '))).toEqual(['yanfu'])
    expect(weeklyActivityKeys(weeklyActivityTasks(catalog, 'event', '战令一键领'))).toEqual(['battlepass'])
    expect(weeklyActivityKeys(weeklyActivityTasks(catalog, 'weekly', 'battlepass'))).toEqual([])
    expect(weeklyActivityKeys(weeklyActivityTasks(catalog, '3day'))).toEqual(['reset_3day'])
  })
})
