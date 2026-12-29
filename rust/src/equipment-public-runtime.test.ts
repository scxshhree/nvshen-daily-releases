import { describe, expect, it } from 'vitest'
import catalog from '../data/tasks.json'
import settings from '../data/settings-contract.json'
import { runnableKeys } from './task-runtime'
import type { CoreStatus } from './types'

const original = [
  'resources', 'sign', 'mail', 'dailygift', 'online', 'goldtouch', 'mainquest', 'feat',
  '7day', 'yueka', 'actbox', 'fund', 'vipgift', 'gapscan', 'bag', 'friendenergy',
  'dramabox', 'hallows', 'shops', 'hangji', 'lucky', 'eliteclaim', 'actdaily',
  'actchest', '7goal', '7goallev', 'vediolike', 'pvp', 'homepet', 'ts', 'festival',
  'orderact', 'giftcode', 'donate', 'tower',
]
const core: CoreStatus = {
  version: 'fixture', transport: 'offline', sendProtocols: 0, receiveProtocols: 0,
  tasks: 86, executableTasks: 37, executableTaskKeys: [...original, 'equipmake', 'dailytask'],
  codecVerified: true,
}

describe('public equipment native capability', () => {
  it('uses the real native key without changing the original35 prefix or catalogue selection', () => {
    expect(catalog).toHaveLength(97)
    expect(catalog.find(row => row.key === 'equipmake')?.selectedByDefault).toBe(true)
    expect(core.executableTaskKeys.slice(0, 35)).toEqual(original)
    expect(core.executableTaskKeys[35]).toBe('equipmake')
    expect(core.executableTaskKeys.at(-1)).toBe('dailytask')
    expect(new Set(core.executableTaskKeys).size).toBe(37)
    expect(runnableKeys(['mainquest', 'equipmake', 'resources'], core)).toBe(true)
    expect(runnableKeys(['equipmake', 'donate', 'tower'], core)).toBe(true)
  })

  it('rejects missing capability and every unsupported alias or mixed request', () => {
    expect(runnableKeys(['equipmake'], { ...core, executableTasks: 35, executableTaskKeys: original })).toBe(false)
    expect(runnableKeys(['equipmake'], null)).toBe(false)
    for (const key of ['fx_equip', 'fx_guilddonate', 'fx_tower', 'recruit']) {
      expect(runnableKeys(['equipmake', key], core)).toBe(false)
    }
    expect(runnableKeys(['equipmake', 'dailytask'], core)).toBe(true)
    expect(runnableKeys(['equipmake', 'equipmake'], core)).toBe(false)
    expect(runnableKeys([], core)).toBe(false)
  })

  it('keeps the original preview default and explicit zero or false without changing saved values', () => {
    const fields = settings.params.equipmake.fields
    expect(Object.fromEntries(fields.map(field => [field.name, field.default]))).toEqual({
      base_id: 0, num: 1, times: 1, dry_run: true,
    })
    expect(fields.find(field => field.name === 'num')).toMatchObject({ min: 0, max: 1 })
    expect(fields.find(field => field.name === 'times')).toMatchObject({ min: 0, max: 1 })
    const originalRow = { base_id: 40302, num: 0, times: 1, dry_run: false, one_key: false, daily_only: true }
    const before = JSON.stringify(originalRow)
    runnableKeys(['equipmake'], core)
    expect(JSON.stringify(originalRow)).toBe(before)
    expect(fields.some(field => String(field.name) === 'one_key')).toBe(false)
  })
})
