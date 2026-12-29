import { describe, expect, it } from 'vitest'
import { runnableKeys } from './task-runtime'
import contract from '../data/settings-contract.json'
import catalog from '../data/tasks.json'
import type { CoreStatus } from './types'

const original = [
  'resources', 'sign', 'mail', 'dailygift', 'online', 'goldtouch', 'mainquest', 'feat',
  '7day', 'yueka', 'actbox', 'fund', 'vipgift', 'gapscan', 'bag', 'friendenergy',
  'dramabox', 'hallows', 'shops', 'hangji', 'lucky', 'eliteclaim', 'actdaily',
  'actchest', '7goal', '7goallev', 'vediolike', 'pvp', 'homepet', 'ts', 'festival',
  'orderact', 'giftcode', 'donate', 'tower', 'equipmake', 'dailytask', 'date',
]
const core: CoreStatus = {
  version: 'fixture', transport: 'fixture', sendProtocols: 0, receiveProtocols: 0,
  tasks: 86, executableTasks: 39, executableTaskKeys: [...original, 'fastcombat'],
  codecVerified: true,
}

describe('native quick battle capability and saved editor contract', () => {
  it('uses the backend capability for single and selected-account task lists', () => {
    expect(runnableKeys(['fastcombat'], core)).toBe(true)
    expect(runnableKeys(['resources', 'fastcombat', 'date'], core)).toBe(true)
    expect(runnableKeys(['fastcombat'], { ...core, executableTasks: 38, executableTaskKeys: original })).toBe(false)
    expect(runnableKeys(['fastcombat'], null)).toBe(false)
    expect(runnableKeys(['fastcombat', 'fastcombat'], core)).toBe(false)
    for (const key of ['dispatch', 'battlepass', 'starup', 'crossladder']) {
      expect(runnableKeys(['fastcombat', key], core)).toBe(false)
    }
  })

  it('preserves the original positive limit, exhaustion switch and paid50 default', () => {
    const fields = contract.params.fastcombat.fields
    expect(Object.fromEntries(fields.map(field => [field.name, field.default]))).toEqual({
      times: 5, stop_on_empty: true, buy_50: true,
    })
    expect(fields.find(field => field.name === 'times')).toMatchObject({ min: 0, max: 11 })
    expect(fields.some(field => field.name === 'dry_run')).toBe(false)
    expect(catalog.find(task => task.key === 'fastcombat')?.selectedByDefault).toBe(true)
  })
})
