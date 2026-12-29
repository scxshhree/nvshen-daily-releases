import { describe, expect, it } from 'vitest'
import { runnableKeys, sameInventorySession, sameResourceSession, sameTaskSession } from './task-runtime'
import type { CoreStatus, LoginSnapshot, ResourceSnapshot } from './types'

const core: CoreStatus = { version: 'test', transport: 'offline', sendProtocols: 0, receiveProtocols: 0, tasks: 86, executableTasks: 1, executableTaskKeys: ['resources'], codecVerified: true }
const result: ResourceSnapshot = { role: { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 1 }, generation: 3, observedAt: '2026-11-02T00:00:00Z', sequence: 5, querySequence: 6, source: 'sessionPush', serverTime: 1793621877, kind: 'queried', fields: [] }
const session: LoginSnapshot = { generation: 3, selected: result.role, connected: true, phase: 'idle', roles: [result.role], discoveryComplete: true, failedServers: [], assets: {} }

describe('typed resource tasks', () => {
  it('invalidates inventory after a bag push, disconnect or role switch',()=>{
    const bag={role:result.role,generation:3,epoch:1,observedAt:'',requestedPages:4,minQuantity:1,pages:[],items:[]}
    expect(sameInventorySession(bag,{...session,inventoryEpoch:1})).toBe(true)
    expect(sameInventorySession(bag,{...session,inventoryEpoch:2})).toBe(false)
    expect(sameInventorySession(bag,{...session,inventoryEpoch:1,connected:false})).toBe(false)
    expect(sameInventorySession(bag,{...session,inventoryEpoch:1,generation:4})).toBe(false)
  })
  it('preserves task outcomes after disconnect without presenting stale resources', () => {
    const disconnected = { ...session, connected:false }
    expect(sameTaskSession(result, disconnected)).toBe(true)
    expect(sameResourceSession(result, disconnected)).toBe(false)
    expect(sameTaskSession(result, { ...disconnected,generation:4 })).toBe(false)
    expect(sameTaskSession(result, { ...disconnected,selected:null })).toBe(false)
  })
  it('enables only complete migrated selections and rejects unknown or duplicate keys', () => {
    expect(runnableKeys(['resources'], core)).toBe(true)
    for (const keys of [[], ['sign'], ['resources', 'sign'], ['resources', 'resources']]) expect(runnableKeys(keys, core)).toBe(false)
    expect(runnableKeys(['resources'], null)).toBe(false)
  })
  it('never displays another role, server, generation or disconnected snapshot', () => {
    expect(sameResourceSession(result, session)).toBe(true)
    expect(sameResourceSession(null, session)).toBe(false)
    expect(sameResourceSession(result, null)).toBe(false)
    for (const changed of [
      { ...session, connected: false }, { ...session, generation: 4 },
      { ...session, selected: { ...result.role, rid: 8 } },
      { ...session, selected: { ...result.role, serverId: 'ns_301' } },
      { ...session, selected: { ...result.role, name: 'Other' } },
    ]) expect(sameResourceSession(result, changed)).toBe(false)
  })
})
