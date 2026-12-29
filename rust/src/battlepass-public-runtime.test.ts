import { describe, expect, it } from 'vitest'
import { runnableKeys } from './task-runtime'
import contract from '../data/settings-contract.json'
import type { CoreStatus } from './types'

const core: CoreStatus = {
  version: 'fixture', transport: 'fixture', sendProtocols: 0, receiveProtocols: 0,
  tasks: 86, executableTasks: 40, executableTaskKeys: ['battlepass', 'resources'],
  codecVerified: true,
}

describe('native battlepass capability and saved options', () => {
  it('requires actual backend capability in both single and batch task selections', () => {
    expect(runnableKeys(['battlepass'], core)).toBe(true)
    expect(runnableKeys(['resources', 'battlepass'], core)).toBe(true)
    expect(runnableKeys(['battlepass'], null)).toBe(false)
    expect(runnableKeys(['battlepass'], { ...core, executableTaskKeys: ['resources'] })).toBe(false)
    expect(runnableKeys(['battlepass', 'battlepass'], core)).toBe(false)
    expect(runnableKeys(['battlepass', 'dispatch'], core)).toBe(false)
  })

  it('keeps seven independent controls and the original purchase defaults', () => {
    const fields = contract.params.battlepass.fields
    expect(Object.fromEntries(fields.map(field => [field.name, field.default]))).toEqual({
      claim: true, meme_only: false, unlock_profitable: true, allow_meme_resources: true,
      max_unlock_cost: 200, max_claim: 50, dry_run: false,
    })
    expect(fields.find(field => field.name === 'max_claim')).toMatchObject({ min: 0, max: 50 })
    expect(fields.find(field => field.name === 'max_unlock_cost')).toMatchObject({ min: 0, max: 10000 })
  })
})
