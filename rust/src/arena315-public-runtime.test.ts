import { describe, expect, it } from 'vitest'
import catalog from '../data/tasks.json'
import contract from '../data/settings-contract.json'
import { runnableKeys } from './task-runtime'
import type { CoreStatus } from './types'

const keys = ['resources','sign','mail','dailygift','online','goldtouch','mainquest','feat',
  '7day','yueka','actbox','fund','vipgift','gapscan','bag','friendenergy','dramabox','hallows',
  'shops','hangji','lucky','eliteclaim','actdaily','actchest','7goal','7goallev','vediolike',
  'pvp','homepet','ts','festival','orderact','giftcode','donate','tower','equipmake','dailytask',
  'date','fastcombat','battlepass','dispatch','stonedun','arena','usegift','guildboss']
const core: CoreStatus = { version: 'fixture', transport: 'offline', sendProtocols: 0,
  receiveProtocols: 0, tasks: 86, executableTasks: keys.length, executableTaskKeys: keys,
  codecVerified: true }
describe('canonical native arena task', () => {
  it('uses the existing capability dispatcher and does not admit aliases or disabled mixed tasks', () => {
    expect(keys).toHaveLength(45); expect(new Set(keys).size).toBe(45)
    expect(catalog.find(row => row.key === 'arena')?.selectedByDefault).toBe(true)
    expect(runnableKeys(['arena'], core)).toBe(true)
    expect(runnableKeys(['resources','arena'], core)).toBe(true)
    expect(runnableKeys(['arena'], { ...core, executableTaskKeys: keys.filter(key => key !== 'arena'), executableTasks: 44 })).toBe(false)
    for (const selection of [[], ['arena','arena'], ['arena','recruit'], ['arena','crossarena'], ['arena','fx_arena']]) {
      expect(runnableKeys(selection, core)).toBe(false)
    }
    expect(runnableKeys(['arena'], null)).toBe(false)
  })
  it('retains the original saved strategy and skip defaults and adds a non-consuming condition switch', () => {
    const fields = contract.params.arena.fields
    expect(fields.map(field => field.name)).toEqual(['times','pick','is_auto','daily_only','max_buy','dry_run'])
    expect(fields.find(field => field.name === 'times')).toMatchObject({ min: 0, max: 10, default: 3 })
    expect(fields.find(field => field.name === 'is_auto')).toMatchObject({ kind: 'bool', default: true })
    expect(fields.find(field => field.name === 'max_buy')).toMatchObject({ min: 0, max: 3, default: 0 })
    expect(fields.find(field => field.name === 'dry_run')).toMatchObject({ kind: 'bool', default: false })
  })
})
