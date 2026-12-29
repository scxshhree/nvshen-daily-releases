import { describe, expect, it } from 'vitest'
import contract from '../data/settings-contract.json'
import { runnableKeys } from './task-runtime'
import type { CoreStatus } from './types'
const original44 = ["resources", "sign", "mail", "dailygift", "online", "goldtouch", "mainquest", "feat", "7day", "yueka", "actbox", "fund", "vipgift", "gapscan", "bag", "friendenergy", "dramabox", "hallows", "shops", "hangji", "lucky", "eliteclaim", "actdaily", "actchest", "7goal", "7goallev", "vediolike", "pvp", "homepet", "ts", "festival", "orderact", "giftcode", "donate", "tower", "equipmake", "dailytask", "date", "fastcombat", "battlepass", "dispatch", "stonedun", "arena", "usegift"]
const core: CoreStatus = {version:'fixture',transport:'offline',sendProtocols:0,receiveProtocols:0,tasks:86,
  executableTasks:45,executableTaskKeys:[...original44,'guildboss'],codecVerified:true}
describe('native guildboss capability and saved parameters', () => {
  it('requires the exact advertised task and rejects aliases, duplicates and disabled mixed work', () => {
    expect(runnableKeys(['guildboss'],core)).toBe(true)
    expect(runnableKeys(['resources','guildboss'],core)).toBe(true)
    for (const keys of [[],['guildboss','guildboss'],['guildrace'],['guildboss','recruit']]) expect(runnableKeys(keys,core)).toBe(false)
    expect(runnableKeys(['guildboss'],{...core,executableTaskKeys:['resources']})).toBe(false)
  })
  it('keeps explicit zero and false controls with the original historical fields retained', () => {
    const fields=contract.params.guildboss.fields
    expect(fields.find(f=>f.name==='want')).toMatchObject({kind:'int',default:3,min:0,max:20})
    expect(fields.find(f=>f.name==='buy_limit')).toMatchObject({default:1,min:0,max:1})
    expect(fields.find(f=>f.name==='dry_run')).toMatchObject({kind:'bool',default:false})
    expect(fields.map(f=>f.name)).toEqual(['want','dry_run','buy_limit','times','formation_type','race_sweep'])
  })
})
