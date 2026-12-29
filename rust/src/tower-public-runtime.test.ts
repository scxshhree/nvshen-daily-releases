import { describe, expect, it } from 'vitest'
import catalog from '../data/tasks.json'
import contract from '../data/settings-contract.json'
import { runnableKeys } from './task-runtime'
import type { CoreStatus } from './types'

const original = [
  'resources', 'sign', 'mail', 'dailygift', 'online', 'goldtouch', 'mainquest', 'feat', '7day',
  'yueka', 'actbox', 'fund', 'vipgift', 'gapscan', 'bag', 'friendenergy', 'dramabox', 'hallows',
  'shops', 'hangji', 'lucky', 'eliteclaim', 'actdaily', 'actchest', '7goal', '7goallev',
  'vediolike', 'pvp', 'homepet', 'ts', 'festival', 'orderact', 'giftcode', 'donate',
]
const core: CoreStatus = {
  version: 'test', transport: 'offline', sendProtocols: 0, receiveProtocols: 0, tasks: 86,
  executableTasks: 35, executableTaskKeys: [...original, 'tower'], codecVerified: true,
}

describe('canonical Tower public task', () => {
  it('uses the exact native capability key while preserving other task and alias boundaries', () => {
    expect(core.executableTaskKeys).toHaveLength(35)
    expect(new Set(core.executableTaskKeys).size).toBe(35)
    expect(core.executableTaskKeys.slice(0, 34)).toEqual(original)
    expect(catalog).toHaveLength(97)
    expect(catalog.find(task => task.key === 'tower')?.selectedByDefault).toBe(true)
    expect(runnableKeys(['mainquest', 'tower', 'resources'], core)).toBe(true)
    expect(runnableKeys(['tower'], { ...core, executableTaskKeys: original, executableTasks: 34 })).toBe(false)
    for (const keys of [[], ['tower', 'tower'], ['tower', 'fx_tower'], ['tower', 'equipmake'], ['tower', 'recruit']]) {
      expect(runnableKeys(keys, core)).toBe(false)
    }
    expect(runnableKeys(['tower'], null)).toBe(false)
  })

  it('keeps the saved zero/dry switches and original three-sweep one-purchase editor limits', () => {
    const fields = contract.params.tower.fields
    expect(fields.map(field => field.name)).toEqual(['times', 'max_buy', 'daily_only', 'sweep_to', 'dry_run'])
    expect(fields.find(field => field.name === 'times')).toMatchObject({ default: 3, min: 0, max: 3 })
    expect(fields.find(field => field.name === 'max_buy')).toMatchObject({ default: 1, min: 0, max: 1 })
    expect(fields.find(field => field.name === 'daily_only')).toMatchObject({ default: true, kind: 'bool' })
    expect(fields.find(field => field.name === 'dry_run')).toMatchObject({ default: false, kind: 'bool' })
    expect(contract.params).not.toHaveProperty('fx_tower')
  })
})
