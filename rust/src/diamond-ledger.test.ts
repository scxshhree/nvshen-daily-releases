import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, type App, type VNodeChild } from 'vue'
import DiamondLedger from './components/DiamondLedger.vue'
import { diamondCategories, diamondLedgerPage, ledgerDate, historyLimit, type DiamondLedgerPage, type LedgerEntry, type LedgerTotals, type RoleLedger } from './diamond-ledger'
import { accountStore } from './accounts'
import { settingsState } from './settings'
const native = vi.hoisted(() => ({ enabled: true, invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => native.enabled, invoke: native.invoke }))
vi.mock('naive-ui', () => ({
  NButton: defineComponent({ props: ['disabled', 'loading'], setup: (props, { attrs, slots }) => () => h('button', { ...attrs, disabled: props.disabled || props.loading }, slots.default?.()) }),
  NDataTable: defineComponent({ props: ['columns', 'data', 'rowKey', 'loading', 'bordered', 'scrollX', 'size'], setup: (props, { slots }) => () => props.data.length ? h('table', [
    h('thead', h('tr', props.columns.map((column: { key: string; title: string }) => h('th', column.title)))),
    h('tbody', props.data.map((row: Record<string, unknown>) => h('tr', { key: props.rowKey(row) }, props.columns.map((column: { key: string; render?: (row: Record<string, unknown>) => VNodeChild }) => h('td', { key: column.key }, [column.render ? column.render(row) : String(row[column.key] ?? '')]))))),
  ]) : h('div', slots.empty?.()) }),
  NDrawer: defineComponent({ props: ['show', 'width'], emits: ['update:show'], setup: (props, { slots,emit }) => () => props.show ? h('aside', { role: 'dialog' }, [h('button',{'aria-label':'关闭明细',onClick:()=>emit('update:show',false)}),slots.default?.()]) : null }),
  NDrawerContent: defineComponent({ props: ['title', 'closable'], setup: (props, { slots }) => () => h('div', [h('h2', props.title), slots.default?.()]) }),
  NSelect:defineComponent({props:['value','options'],emits:['update:value'],setup:(p,{attrs,emit})=>()=>h('select',{...attrs,value:p.value??'',onChange:(e:Event)=>emit('update:value',(e.target as HTMLSelectElement).value||null)},[h('option',{value:''},'全部'),...p.options.map((o:{value:string;label:string})=>h('option',{value:o.value},o.label))])}),
  NPagination:defineComponent({props:['page','itemCount','pageSize','disabled'],emits:['update:page'],setup:(p,{emit})=>()=>h('div',[h('button',{'aria-label':'历史上一页',disabled:p.disabled||p.page<=1,onClick:()=>emit('update:page',p.page-1)}),h('button',{'aria-label':'历史下一页',disabled:p.disabled||p.page*p.pageSize>=p.itemCount,onClick:()=>emit('update:page',p.page+1)})])}),
}))
const totals = (patch: Partial<LedgerTotals> = {}): LedgerTotals => ({ spent: 0, confirmedSpent: 0, accounted: 0, income: 0, pending: 0, pendingCount: 0, reservedToday: 0, ...patch })
function page(name = '原角色'): DiamondLedgerPage {
  const at = 1_794_796_200, day = Math.floor((at + 28800) / 86400), alias = { id: 'saved-a', account: '原账号', channel: 'gjx' }
  const row: RoleLedger = { rid: 42, serverId: 's1', name, aliases: [alias], totals: totals({ spent: 70, confirmedSpent: 20, accounted: 50, income: 9, pending: 60, pendingCount: 1, reservedToday: 70 }),
    categories: Object.fromEntries(Object.keys(diamondCategories).map(key => [key, totals(key === 'tower' ? { spent: 20, confirmedSpent: 20 } : key === 'quickbattle' ? { spent: 50, accounted: 50 } : {})])),
    entries: [{ id: 'old-pending', alias, day: day - 2, category: 'dispatch', reserved: 60, spent: null, income: 0, state: 'pending', created: at - 86400 * 2, updated: at - 86400 * 2 },
      { id: 'accounted', alias, day, category: 'quickbattle', reserved: 50, spent: 50, income: 400, state: 'accounted', created: at, updated: at }], detailsTruncated: false }
  return { sourceAvailable: true, settingsRevision: 'settings-a', accountRevision: 'accounts-a', day, observedAt: at, available: true, initialized: true, rows: [row] }
}
let app: App | undefined, root: HTMLDivElement | undefined
async function flush() { for (let i = 0; i < 8; i++) { await Promise.resolve(); await nextTick() } }
async function mount() { root = document.createElement('div'); document.body.append(root); app = createApp(DiamondLedger); app.mount(root); await flush() }
type Query={settingsRevision:string|null;accountRevision:string|null;rid:number;serverId:string;fromDay:number|null;toDay:number|null;state:string|null;category:string|null;offset:number;limit:number}
function historyReply(q:Query,entries:LedgerEntry[],total=entries.length){return {settingsRevision:q.settingsRevision,accountRevision:q.accountRevision,rid:q.rid,serverId:q.serverId,available:true,initialized:true,offset:q.offset,limit:q.limit,total,entries}}
function reply(command:string,args?:{query:Query}){if(command==='saved_accounts')return{revision:'accounts-a'};if(command==='workspace_settings')return{revision:'settings-a'};if(command==='diamond_ledger_history')return historyReply(args!.query,page().rows[0].entries);return page()}
function click(label:string){root!.querySelector<HTMLButtonElement>(`[aria-label="${label}"]`)!.click()}
async function date(label:string,value:string){const field=root!.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!;field.value=value;field.dispatchEvent(new Event('input',{bubbles:true}));await flush()}
async function select(label:string,value:string){const s=root!.querySelector<HTMLSelectElement>(`[aria-label="${label}"]`)!;s.value=value;s.dispatchEvent(new Event('change',{bubbles:true}));await flush()}
beforeEach(() => { native.enabled = true; native.invoke.mockReset(); native.invoke.mockImplementation(async (command:string,args?:{query:Query}) => reply(command,args)); accountStore.value = { revision: null, accounts: [] }; settingsState.value = { ...settingsState.value, revision: null } })
afterEach(() => { app?.unmount(); root?.remove(); app = undefined; root = undefined })
describe('今日钻石账本', () => {
  it('pages the full role history across aliases, applies UTC+8 day and original state/category filters and keeps today unchanged',async()=>{
    const summary=page(),owner=summary.rows[0],a=owner.aliases[0],b={id:'original-alias-id',account:'第二账号',channel:'h365'}
    owner.aliases.push(b);owner.entries=[];owner.detailsTruncated=true
    const past=summary.day-3
    const data=Array.from({length:201},(_,i):LedgerEntry=>({id:`original-${String(201-i).padStart(3,'0')}`,alias:i%2===0?a:b,category:i%2===0?'tower':'quickbattle',day:past-Math.floor(i/10),state:i%2===0?'confirmed':'accounted',reserved:50,spent:50,income:0,created:summary.observedAt-i*86400,updated:summary.observedAt-i*86400+5}))
    const queries:Query[]=[]
    native.invoke.mockImplementation(async(c:string,args?:{query:Query})=>{
      if(c==='today_diamond_ledger')return summary
      if(c!=='diamond_ledger_history')return reply(c,args)
      const q=args!.query;queries.push(q)
      const matches=data.filter(r=>(q.fromDay===null||r.day>=q.fromDay)&&(q.toDay===null||r.day<=q.toDay)&&(!q.state||q.state===r.state)&&(!q.category||q.category===r.category))
      return historyReply(q,matches.slice(q.offset,q.offset+q.limit),matches.length)
    })
    await mount();expect(queries).toEqual([]);click('查看原角色钻石明细');await flush()
    const dialog=()=>root!.querySelector('[role="dialog"]')!.textContent
    expect(queries[0]).toEqual({settingsRevision:'settings-a',accountRevision:'accounts-a',rid:42,serverId:'s1',fromDay:null,toDay:null,state:null,category:null,offset:0,limit:historyLimit})
    expect(dialog()).toContain('共 201 条');expect(dialog()).toContain('original-201');expect(dialog()).toContain('第二账号 (h365)');expect(dialog()).toContain('original-alias-id')
    expect(dialog()).toContain('创建时间 (UTC+8)');expect(dialog()).toContain('更新时间 (UTC+8)')
    click('历史下一页');await flush();expect(queries.at(-1)?.offset).toBe(historyLimit);expect(dialog()).not.toContain('original-201');expect(dialog()).toContain('original-176')
    await select('账本状态','accounted');await select('账本分类','quickbattle');await date('账本开始日期',ledgerDate(past-1));await date('账本结束日期',ledgerDate(past))
    expect(queries.at(-1)).toMatchObject({offset:0,fromDay:past-1,toDay:past,state:'accounted',category:'quickbattle'});expect(dialog()).toContain('共 10 条')
    const calls=queries.length;await date('账本开始日期',ledgerDate(past+1));expect(queries).toHaveLength(calls);expect(dialog()).toContain('开始日期不能晚于结束日期');expect(dialog()).not.toContain('original-200')
    ;[...root!.querySelectorAll('button')].find(b=>b.textContent==='全部日期')!.click();await flush();expect(queries.at(-1)).toMatchObject({fromDay:null,toDay:null,state:'accounted'});expect(dialog()).toContain('共 100 条')
    expect(native.invoke.mock.calls.filter(c=>c[0]==='today_diamond_ledger')).toHaveLength(1)
  })
  it('hides old entries immediately; filter, new role, close, revision or failure cannot revive a superseded reply',async()=>{
    const summary=page(),first=summary.rows[0],second:RoleLedger={...structuredClone(first),rid:93,name:'新角色',entries:[],aliases:[{id:'saved-b',account:'账号乙',channel:'h365'}]}
    summary.rows=[first,second]
    const reads:{q:Query;resolve:(v:unknown)=>void;reject:(v:unknown)=>void}[]=[]
    native.invoke.mockImplementation((c:string,args?:{query:Query})=>c==='diamond_ledger_history'?new Promise((resolve,reject)=>reads.push({q:args!.query,resolve,reject})):Promise.resolve(c==='today_diamond_ledger'?summary:reply(c,args)))
    const deliver=(i:number,id:string)=>{const {q,resolve}=reads[i],alias=q.rid===42?first.aliases[0]:second.aliases[0];resolve(historyReply(q,[{...first.entries[0],id,alias}]))}
    await mount();click('查看原角色钻石明细');await flush();deliver(0,'first-shown');await flush();expect(root!.textContent).toContain('first-shown')
    await select('账本状态','pending');expect(root!.textContent).not.toContain('first-shown')
    click('查看新角色钻石明细');await flush();deliver(2,'second-shown');await flush();deliver(1,'wrong-late-filter');await flush()
    expect(root!.textContent).toContain('second-shown');expect(root!.textContent).not.toContain('wrong-late-filter')
    await select('账本分类','dispatch');expect(root!.textContent).not.toContain('second-shown');reads[3].reject('账本正忙');await flush();expect(root!.textContent).toContain('账本正忙');expect(root!.textContent).not.toContain('没有匹配记录')
    await select('账本分类','');click('关闭明细');await flush();deliver(4,'closed-late');await flush();expect(root!.querySelector('[role="dialog"]')).toBeNull()
    click('查看原角色钻石明细');await flush();settingsState.value={...settingsState.value,revision:'new-source'}
    await flush();deliver(5,'old-source');await flush();expect(root!.querySelector('[role="dialog"]')).toBeNull();expect(root!.textContent).not.toContain('old-source')
  })
  it('distinguishes no database, uninitialized table and confirmed empty role history, rejecting foreign entries',async()=>{
    let mode='missing'
    native.invoke.mockImplementation(async(c:string,args?:{query:Query})=>{
      if(c!=='diamond_ledger_history')return reply(c,args)
      const q=args!.query
      if(mode==='foreign'){const owner=page().rows[0];return historyReply(q,[{...owner.entries[0],id:'foreign-secret',alias:{...owner.aliases[0],id:'wrong-id'}}])}
      return {...historyReply(q,[]),available:mode!=='missing',initialized:mode==='empty'}
    })
    await mount();click('查看原角色钻石明细');await flush()
    const dialog=()=>root!.querySelector('[role="dialog"]')!.textContent
    expect(dialog()).toContain('原目录中尚无钻石账本');expect(dialog()).not.toContain('共 0 条')
    async function reread(next:string){mode=next;[...root!.querySelectorAll('button')].find(b=>b.textContent==='刷新明细')!.click();await flush()}
    await reread('no-table');expect(dialog()).toContain('原账本尚无消费记录表')
    await reread('empty');expect(dialog()).toContain('共 0 条');expect(dialog()).toContain('没有匹配记录')
    await reread('foreign');expect(dialog()).toContain('账本历史回包与所选角色或筛选条件不符');expect(dialog()).not.toContain('foreign-secret');expect(dialog()).not.toContain('共 0 条')
  })
  it('keeps accounted spending separate and shows original old pending details', async () => {
    await mount(); expect(root!.textContent).toContain('其中待核实记账'); expect(root!.textContent).toContain('70'); expect(root!.textContent).toContain('60 (1笔)'); expect(root!.textContent).toContain('通天塔 20');
    expect(native.invoke).toHaveBeenCalledWith('today_diamond_ledger', { query: { settingsRevision: 'settings-a', accountRevision: 'accounts-a' } });
    root!.querySelector<HTMLButtonElement>('[aria-label="查看原角色钻石明细"]')!.click(); await flush();
    expect(root!.querySelector('[role="dialog"]')!.textContent).toContain('待核实记账'); expect(root!.querySelector('[role="dialog"]')!.textContent).toContain('派遣刷新'); expect(root!.querySelector('[role="dialog"]')!.textContent).toContain('60');
    expect(root!.textContent).toContain('关联奖励只累计已确认记录');
  })
  it('opens both kinds of unresolved debit across all dates without accepting settled entries', async () => {
    const summary=page(), [pending,accounted]=summary.rows[0]!.entries
    summary.rows[0]!.totals=totals({pending:60,pendingCount:1})
    let wrong=false
    native.invoke.mockImplementation(async(c:string,args?:{query:Query})=>{
      if(c==='today_diamond_ledger')return summary
      if(c!=='diamond_ledger_history')return reply(c,args)
      const q=args!.query
      return historyReply(q,wrong?[{...accounted,id:'confirmed-outside-filter',state:'confirmed'}]:[{...accounted,day:accounted.day-3,alias:null},pending])
    })
    await mount();click('查看原角色待核实明细');await flush()
    const dialog=()=>root!.querySelector('[role="dialog"]')!.textContent
    expect(native.invoke).toHaveBeenLastCalledWith('diamond_ledger_history',{query:{settingsRevision:'settings-a',accountRevision:'accounts-a',rid:42,serverId:'s1',fromDay:null,toDay:null,state:'unverified',category:null,offset:0,limit:historyLimit}})
    expect(dialog()).toContain('old-pending');expect(dialog()).toContain('待核实记账');expect(dialog()).toContain('共 2 条')
    expect(dialog()).toContain('原账号别名未保存');expect(dialog()).toContain('原账号 (gjx)')
    wrong=true;click('查看原角色待核实明细');await flush()
    expect(dialog()).toContain('所选角色或筛选条件不符');expect(dialog()).not.toContain('confirmed-outside-filter')
    click('查看原角色钻石明细');await flush()
    expect(native.invoke.mock.lastCall?.[1]?.query.state).toBeNull()
    expect(dialog()).toContain('confirmed-outside-filter')
  })
  it('distinguishes missing task source, missing database, old schema and zero spending', async () => {
    let result: DiamondLedgerPage = { ...page(), sourceAvailable: false, available: false, initialized: false, rows: [] }
    native.invoke.mockImplementation(async (command: string) => command === 'today_diamond_ledger' ? result : reply(command)); await mount(); expect(root!.textContent).toContain('工作区未就绪')
    result = { ...result, sourceAvailable: true }; root!.querySelector<HTMLButtonElement>('button')!.click(); await flush(); expect(root!.textContent).toContain('当前目录尚无钻石账本')
    result = { ...result, available: true }; root!.querySelector<HTMLButtonElement>('button')!.click(); await flush(); expect(root!.textContent).toContain('账本尚无消费记录表')
    result = page(); result.rows[0]!.totals = totals(); result.rows[0]!.categories = Object.fromEntries(Object.keys(diamondCategories).map(key => [key, totals()])); result.rows[0]!.entries = []; root!.querySelector<HTMLButtonElement>('button')!.click(); await flush(); expect(root!.textContent).toContain('原角色'); expect(root!.textContent).toContain('0 (0笔)')
  })
  it('invalidates an old request on saved-account changes and ignores unmounted completion', async () => {
    const pending: Array<(value: DiamondLedgerPage) => void> = []
    native.invoke.mockImplementation((command: string) => command === 'today_diamond_ledger' ? new Promise<DiamondLedgerPage>(resolve => pending.push(resolve)) : Promise.resolve(reply(command)))
    await mount(); expect(pending).toHaveLength(1)
    accountStore.value = { revision: 'accounts-a', accounts: [] }; await flush(); expect(pending).toHaveLength(2)
    pending[1]!(page('新角色')); await flush(); pending[0]!(page('旧角色')); await flush(); expect(root!.textContent).toContain('新角色'); expect(root!.textContent).not.toContain('旧角色')
    root!.querySelector<HTMLButtonElement>('button')!.click(); await flush(); expect(pending).toHaveLength(3); app!.unmount(); app = undefined; pending[2]!(page('迟到角色')); await flush(); expect(root!.textContent).not.toContain('迟到角色')
  })
  it('clears stale rows on failure and never invokes the ledger in browser preview', async () => {
    await mount(); expect(root!.textContent).toContain('原角色'); native.invoke.mockRejectedValue('原账本正在占用'); root!.querySelector<HTMLButtonElement>('button')!.click(); await flush(); expect(root!.textContent).toContain('原账本正在占用'); expect(root!.textContent).not.toContain('原角色')
    app!.unmount(); app = undefined; native.enabled = false; native.invoke.mockClear(); await mount(); expect(native.invoke).not.toHaveBeenCalled(); expect(root!.textContent).toContain('未连接应用内核')
  })
  it('refuses a different revision or an accounted row falsely promoted by malformed totals', () => {
    expect(() => diamondLedgerPage(page(), 'changed', 'accounts-a')).toThrow(); const invalid = page(); invalid.rows[0]!.totals.confirmedSpent = 70; expect(() => diamondLedgerPage(invalid, 'settings-a', 'accounts-a')).toThrow()
  })
})
