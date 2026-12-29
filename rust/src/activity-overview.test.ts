import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { createApp, defineComponent, h, nextTick, reactive, type App } from 'vue'
import ActivityOverview from './components/ActivityOverview.vue'
import { activityClaimScope, type ActivityClaimTarget } from './activity-details'
import type { ActivityDetailSnapshot, ActivityEntry, ActivitySnapshot } from './types'

let app: App | undefined
let root: HTMLDivElement
const snapshot: ActivitySnapshot = { role: { rid: 7, serverId: 'ns_300', name: 'Fixture', level: 1 }, generation: 1, epoch: 0, observedAt: '2026-11-02T12:00:00Z', serverTime: 1793621877,cadenceByBid:{1:'weekly',2:'daily'},
  activities: [
    { bid: 1, campId: 1, panelType: 1, cliType: 1, title: 'Fixture Reward', subtitle: 'Free', rule: '<script>alert("fixture")</script>', timeLabel: '', endsAt: null, remainingSeconds: 0, claimable: 2 },
    { bid: 2, campId: 1, panelType: 1, cliType: 1, title: 'Other Activity', subtitle: '', rule: '充值100钻石领取', timeLabel: '', endsAt: 1793708277, remainingSeconds: 100, claimable: 0 },
  ] }
interface Props { snapshot: ActivitySnapshot | null; busy:boolean; connected:boolean; error:string;details?:Record<number,ActivityDetailSnapshot>;detailErrors?:Record<number,string>;detailBusyBid?:number|null;stopId?:string|null;countBusy?:boolean;claimSupported?:boolean;claimEnabled?:boolean }
function mount(props:Props, events: { onRefresh?: () => void; onStop?: (id:string) => void;onCount?:(bids:number[])=>void;onDetail?:(bid:number,force:boolean)=>void;onClaim?:(target:ActivityClaimTarget,identity:string)=>void } = {}) {
  root = document.createElement('div'); document.body.append(root)
  const view=reactive(props)
  app = createApp(defineComponent({setup:()=>()=>h(ActivityOverview,{...view,...events})}));app.mount(root);return view
}
function details(event:ActivityEntry,count:number):ActivityDetailSnapshot{return {role:snapshot.role,generation:snapshot.generation,epoch:snapshot.epoch,event,serverTime:snapshot.serverTime,expiresAt:null,cacheAgeSeconds:0,observedAt:snapshot.observedAt,route:event.detailRoute!,finish:0,rows:Array.from({length:count},(_,i)=>({aim:i+1,condition:'满足条件',status:'未达成',rewards:[{bid:3,name:'钻石',num:10},{bid:1,name:'金币',num:500}]})),observations:[]}}
async function settle() { await nextTick(); await Promise.resolve(); await nextTick() }
async function choose(label:string,value:string){
  const trigger=root.querySelector<HTMLElement>(`[aria-label="${label}"] .n-base-selection`)!
  trigger.dispatchEvent(new MouseEvent('mousedown',{bubbles:true,button:0}));trigger.click();await settle()
  const option=[...document.querySelectorAll<HTMLElement>('.n-base-select-option')]
    .find(node=>node.textContent?.trim()===value&&node.closest('.n-base-select-menu')&&!node.closest('.fade-in-scale-up-transition-leave-active'))
  expect(option).toBeDefined();option!.click();await settle()
}
const originalScrollTo=Object.getOwnPropertyDescriptor(HTMLElement.prototype,'scrollTo')
beforeEach(()=>{if(!originalScrollTo)Object.defineProperty(HTMLElement.prototype,'scrollTo',{configurable:true,value:()=>{}})})
afterEach(() => {
  app?.unmount(); app = undefined; root?.remove()
  if(!originalScrollTo)Reflect.deleteProperty(HTMLElement.prototype,'scrollTo')
})

describe('activity snapshot view', () => {
  it('renders server counts and unknown end times without adding a claim action', async () => {
    mount({ snapshot, busy: false, connected: true, error: '' }); await settle()
    expect(root.textContent).toContain('Fixture Reward'); expect(root.textContent).toContain('未提供')
    expect(root.textContent).not.toContain('常驻'); expect(root.textContent).not.toContain('立即领取')
    expect(root.querySelector('script')).toBeNull()
  })
  it('shows native remaining time including absolute-only deadlines and known permanent activities', async () => {
    const fixture=snapshot.activities[0]!
    const activities:ActivityEntry[]=[
      {...fixture,bid:10,title:'Absolute',endsAt:snapshot.serverTime+90000},
      {...fixture,bid:11,title:'Bounded',endsAt:snapshot.serverTime+90,remainingSeconds:1000},
      {...fixture,bid:12,title:'Permanent'},
      {...fixture,bid:13,title:'Unknown'},
    ]
    mount({snapshot:{...snapshot,activities,cadenceByBid:{12:'permanent'}},busy:false,connected:true,error:''})
    await settle()
    const cells=[...root.querySelectorAll('tr')].filter(row=>row.querySelector('td'))
    expect(cells.map(row=>row.querySelector('.account-identity span')?.textContent)).toEqual(['Absolute','Bounded','Permanent','Unknown'])
    expect(cells.map(row=>row.lastElementChild?.querySelector('span')?.textContent)).toEqual(['1天1时','1分','常驻','未提供'])
    expect(cells[0]?.lastElementChild?.querySelector('small')?.textContent).toMatch(/\d{2}:\d{2}/)
  })
  it('filters claimable activities and searches rule text', async () => {
    mount({ snapshot, busy: false, connected: true, error: '' }); await settle()
    const filter = [...root.querySelectorAll('button')].find(button => button.textContent?.startsWith('可领取'))!
    filter.click(); await settle()
    expect(root.textContent).toContain('Fixture Reward'); expect(root.textContent).not.toContain('Other Activity')
    ;[...root.querySelectorAll('button')].find(button => button.textContent?.startsWith('全部'))!.click(); await settle()
    const search = root.querySelector<HTMLInputElement>('input[placeholder="搜索活动"]')!
    search.value = '充值100'; search.dispatchEvent(new Event('input', { bubbles: true })); await settle()
    expect(root.textContent).toContain('Other Activity'); expect(root.textContent).not.toContain('Fixture Reward')
  })
  it('filters by native cadence, sorts by the selected order and searches the activity id', async () => {
    const calls:number[][]=[]
    const events=[{...snapshot.activities[0],bid:101,detailRoute:'general' as const},{...snapshot.activities[1],bid:202,detailRoute:'general' as const}]
    const view=mount({snapshot:{...snapshot,activities:events,cadenceByBid:{101:'weekly',202:'daily'}},busy:false,connected:true,error:''},{onCount:bids=>calls.push(bids)})
    await settle()
    expect([...root.querySelectorAll('tr')].find(row=>row.querySelector('td'))?.textContent).toContain('Other Activity')
    await choose('活动排序','按周期')
    expect([...root.querySelectorAll('tr')].find(row=>row.querySelector('td'))?.textContent).toContain('Fixture Reward')
    await choose('活动周期','每日')
    expect(root.textContent).toContain('Other Activity');expect(root.textContent).not.toContain('Fixture Reward')
    root.querySelector<HTMLButtonElement>('button[aria-label="读取筛选活动条数"]')!.click()
    expect(calls).toEqual([[202]])
    await choose('活动周期','全部周期')
    const input=root.querySelector<HTMLInputElement>('input[placeholder="搜索活动"]')!
    input.value='101';input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    expect(root.textContent).toContain('Fixture Reward');expect(root.textContent).not.toContain('Other Activity')
    view.snapshot={...view.snapshot!,cadenceByBid:{}};await settle()
    expect(root.textContent).toContain('未确认')
  })
  it('refresh and cancel are explicit events rather than component-side network calls', async () => {
    let refreshes = 0
    mount({ snapshot: null, busy: false, connected: true, error: '' }, { onRefresh: () => refreshes++ }); await settle()
    expect(refreshes).toBe(0); root.querySelector<HTMLButtonElement>('button[aria-label="刷新活动"]')!.click(); expect(refreshes).toBe(1)
    app!.unmount(); root.remove()
    const stops:string[]=[]
    mount({ snapshot: null, busy: true, connected: false, error: '',stopId:'catalog:3' }, { onStop: id=>stops.push(id) }); await settle()
    root.querySelector<HTMLButtonElement>('button[aria-label="停止活动查询"]')!.click(); expect(stops).toEqual(['catalog:3'])
  })
  it('disconnected and failed states remain visible without pretending an empty response succeeded', async () => {
    mount({ snapshot: null, busy: false, connected: false, error: '目录身份不一致' }); await settle()
    expect(root.querySelector<HTMLButtonElement>('button[aria-label="刷新活动"]')!.disabled).toBe(true)
    expect(root.textContent).toContain('未连接游戏会话'); expect(root.querySelector('[role="alert"]')?.textContent).toContain('身份不一致')
  })
  it('counts only scoped successful detail rows, independently of catalog claims and items',async()=>{
    const events:ActivityEntry[]=Array.from({length:8},(_,i)=>({...snapshot.activities[0],bid:i+1,title:`Fixture ${i+1}`,claimable:7,detailRoute:i===2?'exchange':i===6?'unavailable':'general'}))
    const answered=Object.fromEntries(events.slice(0,5).map((row,i)=>[row.bid,details(row,i===1?0:2)]))
    const foreign={...details(events[7],3),role:{...snapshot.role,rid:999}}
    mount({snapshot:{...snapshot,activities:events},busy:false,connected:true,error:'',details:{...answered,8:foreign},detailErrors:{4:'拒绝'},detailBusyBid:5});await settle()
    const rowTexts=events.map(event=>[...root.querySelectorAll('tr')].find(row=>row.querySelector('.account-identity span')?.textContent===event.title)?.textContent)
    for(const [i,label] of ['2 项任务','0 项任务','2 行','读取失败','读取中','未读取','不支持','未读取'].entries())expect(rowTexts[i]).toContain(label)
    expect(rowTexts[0]).not.toContain('4 项任务');expect(rowTexts[7]).not.toContain('3 项任务')
  })
  it('only a user action emits the unique supported bids from the current filter',async()=>{
    const rows:ActivityEntry[]=[{...snapshot.activities[0],detailRoute:'general'}, {...snapshot.activities[1],detailRoute:'exchange'},
      {...snapshot.activities[0],bid:3,detailRoute:'unavailable'}, {...snapshot.activities[0],detailRoute:'general'}]
    const requests:number[][]=[],stops:string[]=[]
    const view=mount({snapshot:{...snapshot,activities:rows},busy:false,connected:true,error:''},{onCount:ids=>requests.push(ids),onStop:id=>stops.push(id)})
    await settle()
    const count=()=>root.querySelector<HTMLButtonElement>('button[aria-label="读取筛选活动条数"]')
    expect(requests).toEqual([]);count()!.click();expect(requests).toEqual([[2,1]])
    ;[...root.querySelectorAll('button')].find(b=>b.textContent?.startsWith('可领取'))!.click();await settle()
    expect(requests).toHaveLength(1);count()!.click();expect(requests[1]).toEqual([1])
    view.countBusy=true;view.stopId='count:1';await settle();expect(count()).toBeNull()
    const first=root.querySelector<HTMLButtonElement>('button[data-request-id="count:1"]')!
    view.stopId='count:2';await settle();first.click();expect(stops).not.toContain('count:2')
    root.querySelector<HTMLButtonElement>('button[data-request-id="count:2"]')!.click();expect(stops.at(-1)).toBe('count:2')
    view.connected=false;view.countBusy=false;view.stopId=null;await settle()
    expect(count()!.disabled).toBe(true);count()!.click();expect(requests).toHaveLength(2)
  })
  it('shows a native task count even when there are no displayable reward rows',async()=>{
    const event:ActivityEntry={...snapshot.activities[0],detailRoute:'general'}
    mount({snapshot:{...snapshot,activities:[event]},busy:false,connected:true,error:'',details:{[event.bid]:{...details(event,0),taskCount:4}}})
    await settle();expect(root.textContent).toContain('4 项任务');expect(root.textContent).not.toContain('0 项任务')
  })
  it.each([
    { bid:97006,panelType:112,cliType:15,title:'阿璃试炼',detailRoute:'ailiTrial',label:'当前关卡',status:'已领取' },
    { bid:97060,panelType:106,cliType:54,title:'夺宝奇兵',detailRoute:'treasureDial',label:'累计抽取',status:'可领取' },
  ] as const)('opens and refreshes $title without offering a whole-activity claim',async({label,status,...identity})=>{
    const event:ActivityEntry={...snapshot.activities[0],...identity}
    const detail=details(event,1)
    detail.observations=[{label,state:'info',detail:'3'}]
    detail.rows[0]!.status=status
    const requests:[number,boolean][]=[]
    mount({snapshot:{...snapshot,activities:[event]},busy:false,connected:true,error:'',claimSupported:true,claimEnabled:true,
      details:{[event.bid]:detail}},{onDetail:(bid,force)=>requests.push([bid,force])})
    await settle()
    root.querySelector<HTMLElement>('.n-data-table-expand-trigger')!.click();await settle()
    const section=root.querySelector('.activity-detail')!
    expect(section.textContent).toContain(label)
    expect(section.textContent).toContain(status)
    expect(section.textContent).not.toContain('领取本活动奖励')
    expect(!!section.querySelector('button[aria-label="领取第 1 档奖励"]')).toBe(status==='可领取')
    section.querySelector<HTMLButtonElement>('button[aria-label="刷新活动详情"]')!.click()
    expect(requests).toEqual([[event.bid,false],[event.bid,true]])
  })
  it('offers only current configured claimable tiers and rejects an old tier control',async()=>{
    const event:ActivityEntry={...snapshot.activities[0],bid:97006,panelType:112,cliType:15,detailRoute:'ailiTrial'}
    const catalog={...snapshot,activities:[event]}
    const detail=details(event,5)
    const reward=detail.rows[1]!.rewards
    detail.rows=[{...detail.rows[0]!,status:'已领取'},{...detail.rows[1]!,status:'可领取'},
      {...detail.rows[2]!,status:'先领前档'},{...detail.rows[3]!,status:'可领取',rewards:[]},detail.rows[4]!]
    const claims:[ActivityClaimTarget,string][]=[]
    const view=mount({snapshot:catalog,busy:false,connected:true,error:'',claimSupported:true,claimEnabled:true,
      details:{[event.bid]:detail}},{onClaim:(target,identity)=>claims.push([target,identity])})
    const controls=()=>[...root.querySelectorAll<HTMLButtonElement>('button[aria-label^="领取第"]')]
    await settle();root.querySelector<HTMLElement>('.n-data-table-expand-trigger')!.click();await settle()
    expect(controls().map(button=>button.getAttribute('aria-label'))).toEqual(['领取第 2 档奖励'])
    const old=controls()[0]!
    const target={kind:'tier',bid:event.bid,aim:2} as const
    expect(claims).toHaveLength(0);old.click()
    expect(claims).toEqual([[target,activityClaimScope(target,catalog)!.identity]])
    view.details={[event.bid]:{...detail,rows:[{...detail.rows[1]!,status:'已领取'},{...detail.rows[2]!,status:'可领取',rewards:reward}]}}
    await settle();old.click()
    expect(claims).toHaveLength(1)
    expect(controls().map(button=>button.getAttribute('aria-label'))).toEqual(['领取第 3 档奖励'])
    expect(activityClaimScope({...target,aim:3},catalog)?.identity).not.toBe(activityClaimScope(target,catalog)?.identity)
    view.claimEnabled=false;await settle()
    expect(controls()[0]!.disabled).toBe(true);controls()[0]!.click()
    expect(claims).toHaveLength(1)
  })
  it('a reused activity id under a new role closes the expanded row without querying',async()=>{
    const event:ActivityEntry={...snapshot.activities[0],detailRoute:'general'},calls:number[]=[]
    const view=mount({snapshot:{...snapshot,activities:[event]},busy:false,connected:true,error:'',details:{1:details(event,1)}},{onDetail:bid=>calls.push(bid)})
    await settle();root.querySelector<HTMLElement>('.n-data-table-expand-trigger')!.click();await settle()
    expect(root.textContent).toContain('满足条件');expect(calls).toEqual([1])
    view.snapshot={...snapshot,role:{...snapshot.role,rid:89},activities:[event]}
    await settle();expect(root.querySelector('.activity-detail')).toBeNull();expect(root.textContent).not.toContain('1 项任务');expect(calls).toEqual([1])
  })
  it('keeps the entire selected cadence and rejects an older cadence control',async()=>{
    const events:ActivityEntry[]=[{...snapshot.activities[0],bid:101,detailRoute:'general'}, {...snapshot.activities[1],bid:102,detailRoute:'general'},
      {...snapshot.activities[0],bid:203,title:'Daily fixture',detailRoute:'general'}]
    const catalog:ActivitySnapshot={...snapshot,activities:events,cadenceByBid:{101:'weekly',102:'weekly',203:'daily'}}
    const claims:[ActivityClaimTarget,string][]=[]
    mount({snapshot:catalog,busy:false,connected:true,error:'',claimSupported:true,claimEnabled:true},{onClaim:(target,identity)=>claims.push([target,identity])})
    await settle()
    await choose('活动周期','每周')
    const input=root.querySelector<HTMLInputElement>('input[placeholder="搜索活动"]')!
    input.value='101';input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    expect(root.textContent).not.toContain('Other Activity')
    const old=[...root.querySelectorAll('button')].find(button=>button.textContent?.trim()==='领取每周活动奖励')!
    expect(claims).toHaveLength(0);old.click()
    const weekly={kind:'cadence',cadence:'weekly'} as const
    expect(activityClaimScope(weekly,catalog)?.bids).toEqual([101,102])
    expect(claims).toEqual([[weekly,activityClaimScope(weekly,catalog)!.identity]])
    await choose('活动周期','每日')
    old.click()
    expect(claims).toHaveLength(1)
  })
  it('offers a single claim only from the current matching detail with a claimable reward',async()=>{
    const event:ActivityEntry={...snapshot.activities[0],panelType:16,detailRoute:'general'}
    const detail={...details(event,1),finish:1}
    const catalog={...snapshot,activities:[event]}
    const claims:[ActivityClaimTarget,string][]=[]
    const view=mount({snapshot:catalog,busy:false,connected:true,error:'',claimSupported:true,claimEnabled:true,
      details:{[event.bid]:{...detail,rows:detail.rows.map(row=>({...row,status:'可兑换'}))}}},{onClaim:(target,identity)=>claims.push([target,identity])})
    const button=()=>[...root.querySelectorAll('button')].find(b=>b.textContent?.trim()==='领取本活动奖励')
    await settle();root.querySelector<HTMLElement>('.n-data-table-expand-trigger')!.click();await settle()
    expect(button()).toBeUndefined()
    view.details={[event.bid]:{...detail,rows:detail.rows.map(row=>({...row,status:'可领取'}))}}
    await settle()
    const original=button()!
    expect(original.disabled).toBe(false);original.click()
    const target={kind:'single',bid:event.bid} as const
    expect(claims).toEqual([[target,activityClaimScope(target,catalog)!.identity]])
    view.snapshot={...catalog,role:{...catalog.role,rid:9}}
    await settle();original.click()
    expect(button()).toBeUndefined();expect(claims).toHaveLength(1)
  })
})
