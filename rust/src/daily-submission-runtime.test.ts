import { describe, expect, it } from 'vitest'
import catalog from '../data/tasks.json'
import settings from '../data/settings-contract.json'
import { runnableKeys } from './task-runtime'
import type { CoreStatus } from './types'

const original = [
  'resources', 'sign', 'mail', 'dailygift', 'online', 'goldtouch', 'mainquest', 'feat', '7day',
  'yueka', 'actbox', 'fund', 'vipgift', 'gapscan', 'bag', 'friendenergy', 'dramabox', 'hallows',
  'shops', 'hangji', 'lucky', 'eliteclaim', 'actdaily', 'actchest', '7goal', '7goallev',
  'vediolike', 'pvp', 'homepet', 'ts', 'festival', 'orderact', 'giftcode', 'donate', 'tower',
]
const core: CoreStatus = {
  version: 'fixture', transport: 'offline', sendProtocols: 0, receiveProtocols: 0,
  tasks: 86, executableTasks: 37, executableTaskKeys: [...original, 'equipmake', 'dailytask'],
  codecVerified: true,
}

describe('canonical daily submission alias', () => {
  it('uses only the native capability key without widening an unmigrated mixed selection', () => {
    expect(catalog).toHaveLength(97)
    expect(catalog.find(row => row.key === 'dailytask')?.selectedByDefault).toBe(true)
    expect(runnableKeys(['dailytask', 'mainquest', 'resources'], core)).toBe(true)
    expect(runnableKeys(['dailytask'], { ...core, executableTasks: 35, executableTaskKeys: original })).toBe(false)
    for (const keys of [[], ['dailytask', 'dailytask'], ['dailytask', 'recruit']]) {
      expect(runnableKeys(keys, core)).toBe(false)
    }
    expect(runnableKeys(['dailytask', 'equipmake'], core)).toBe(true)
    expect(runnableKeys(['dailytask'], null)).toBe(false)
  })

  it('preserves original false and zero editor values without adding a chest or mainquest limit', () => {
    const fields = settings.params.dailytask.fields
    expect(fields.map(field => field.name)).toEqual(['only_ready', 'stop_at'])
    expect(fields[0]).toMatchObject({ default: true, kind: 'bool' })
    expect(fields[1]).toMatchObject({ default: 100, min: 0, max: 999 })
    const saved = { only_ready: false, stop_at: 0, dry_run: true, claim_chest: false, unknown: [0, false] }
    const before = JSON.stringify(saved)
    runnableKeys(['dailytask'], core)
    expect(JSON.stringify(saved)).toBe(before)
    expect(fields.some(field => String(field.name) === 'max_claim')).toBe(false)
    expect(fields.some(field => String(field.name) === 'claim_chest')).toBe(false)
  })
})
