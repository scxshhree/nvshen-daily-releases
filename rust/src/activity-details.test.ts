import { afterEach, describe, expect, it } from 'vitest'
import { createApp, nextTick, type App } from 'vue'
import { DetailLane, sameActivityDetail } from './activity-details'
import ActivityDetail from './components/ActivityDetail.vue'
import type { ActivityDetailSnapshot, ActivitySnapshot, LoginSnapshot } from './types'
const role={rid:7,serverId:'ns_300',name:'Fixture',level:67}
const event={bid:7,campId:1,panelType:16,cliType:15,title:'Fixture',subtitle:'',rule:'',timeLabel:'',endsAt:null,remainingSeconds:0,claimable:1,detailRoute:'general' as const}
const value:ActivityDetailSnapshot={
  role,generation:2,epoch:1,event,serverTime:1793621877,expiresAt:null,cacheAgeSeconds:0,observedAt:'2026-11-03T01:00:00Z',route:'general',finish:7,
  rows:[{aim:14,condition:'充值目标：200 H币；当前累计：100 H币',status:'未达成',rewards:[{bid:3,name:'鑽石',num:100}]}],observations:[],
}
const session:LoginSnapshot={generation:2,selected:role,connected:true,activityEpoch:1,phase:'idle',roles:[role],discoveryComplete:true,failedServers:[],assets:null}
const catalog:ActivitySnapshot={role,generation:2,epoch:1,serverTime:value.serverTime,observedAt:'',activities:[event]}
let app:App|undefined,root:HTMLDivElement
afterEach(()=>{app?.unmount();app=undefined;root?.remove()})
describe('activity details and foreground ownership',()=>{
  it('uses a preloaded current detail only for the same role, day, generation and camp',()=>{
    expect(sameActivityDetail(value,session,catalog,10)).toBe(true)
    for(const changed of [{...session,connected:false},{...session,generation:3},{...session,activityEpoch:2},{...session,selected:{...role,rid:8}}])
      expect(sameActivityDetail(value,changed,catalog,10)).toBe(false)
    expect(sameActivityDetail(value,session,{...catalog,activities:[{...event,campId:2}]},10)).toBe(false)
    expect(sameActivityDetail(value,session,{...catalog,activities:[{...event,detailRoute:'unavailable'}]},10)).toBe(false)
    expect(sameActivityDetail({...value,event:{...event,detailRoute:'exchange'}},session,catalog,10)).toBe(false)
    expect(sameActivityDetail(value,session,{...catalog,role:{...role,rid:8}},10)).toBe(false)
    expect(sameActivityDetail(value,session,{...catalog,activities:[{...event,endsAt:1793800000}]},10)).toBe(false)
    expect(sameActivityDetail(value,session,{...catalog,activities:[{...event,rewardTitle:'new-banner'}]},10)).toBe(false)
    expect(sameActivityDetail(value,session,catalog,300)).toBe(false)
    expect(sameActivityDetail({...value,expiresAt:value.serverTime+5},session,catalog,5)).toBe(false)
    const midnight=Math.floor((value.serverTime+28800)/86400)*86400+86400-28800-1
    expect(sameActivityDetail({...value,serverTime:midnight},session,catalog,2)).toBe(false)
  })
  it('waits for one owned read, then runs foreground work once and never starts another warm read',async()=>{
    const lane=new DetailLane(),calls:string[]=[]
    let release!:()=>void
    const gate=new Promise<void>(resolve=>release=resolve)
    const warm=lane.warm(async()=>{calls.push('warm-start');await gate;calls.push('warm-end')})
    await Promise.resolve()
    const manual=lane.foreground(async()=>{calls.push('manual');return 'done'})
    await lane.warm(async()=>{calls.push('extra-warm')})
    expect(calls).toEqual(['warm-start'])
    release();await warm;expect(await manual).toBe('done')
    expect(calls).toEqual(['warm-start','warm-end','manual'])
  })
  it('serializes multiple foreground requests and does not replay a failed read',async()=>{
    const lane=new DetailLane(),calls:string[]=[]
    const first=lane.foreground(async()=>{calls.push('first');throw Error('read failed')})
    const next=lane.foreground(async()=>{calls.push('next')})
    await expect(first).rejects.toThrow('read failed');await next
    expect(calls).toEqual(['first','next'])
  })
  it('global stop discards queued actions while the already-owned read finishes normally',async()=>{
    const lane=new DetailLane(),calls:string[]=[]
    let release!:()=>void
    const gate=new Promise<void>(resolve=>release=resolve)
    const warm=lane.warm(async()=>{calls.push('read');await gate})
    await Promise.resolve()
    const queued=lane.foreground(async()=>{calls.push('must-not-run')})
    const rejected=expect(queued).rejects.toBe('已取消排队操作')
    lane.cancelQueued();release();await warm;await rejected
    await lane.foreground(async()=>{calls.push('new-explicit-action')})
    expect(calls).toEqual(['read','new-explicit-action'])
  })
  it('renders native prices, status and rewards without empty conditions or HTML execution',async()=>{
    root=document.createElement('div');document.body.append(root)
    app=createApp(ActivityDetail,{snapshot:{...value,rows:[...value.rows,{aim:2,condition:'需购买礼包，价格未返回',status:'待補簽',rewards:[{bid:9,name:'<script>Fixture</script>',num:1}]}]},busy:false,error:'',supported:true,connected:true})
    app.mount(root);await nextTick()
    expect(root.textContent).toContain('充值目标：200 H币')
    expect(root.textContent).toContain('鑽石 × 100')
    expect(root.textContent).toContain('待補簽')
    expect(root.querySelector('script')).toBeNull()
    expect(root.textContent).not.toContain('立即购买')
  })
  it('renders both battle pass tracks with the same reward id without replacing either row',async()=>{
    root=document.createElement('div');document.body.append(root)
    const rows=[{...value.rows[0],label:'初級戰令 · 档位 14'},{...value.rows[0],label:'高級戰令 · 档位 14',status:'未解锁'}]
    app=createApp(ActivityDetail,{snapshot:{...value,route:'battlePass',rows},busy:false,error:'',supported:true,connected:true})
    app.mount(root);await nextTick()
    expect(root.querySelectorAll('.activity-reward-row')).toHaveLength(2)
    expect(root.textContent).toContain('初級戰令 · 档位 14')
    expect(root.textContent).toContain('高級戰令 · 档位 14')
  })
})
