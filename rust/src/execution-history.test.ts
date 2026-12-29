import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, nextTick, type App } from 'vue'
import ExecutionHistory from './components/ExecutionHistory.vue'
import type { ExecutionRecord } from './types'

const native=vi.hoisted(()=>({enabled:true,invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>native.enabled,invoke:native.invoke}))
vi.mock('naive-ui', async importOriginal => {
  const actual=await importOriginal<typeof import('naive-ui')>()
  const {defineComponent,h}=await import('vue')
  return {...actual,NDatePicker:defineComponent({
    inheritAttrs:false,
    emits:['update:formattedValue'],
    setup:(_,{emit})=>()=>h('div',[
      h('button',{type:'button','aria-label':'选择日期范围',onClick:()=>emit('update:formattedValue',['2026-11-02','2026-11-03'])}),
      h('button',{type:'button','aria-label':'清空日期范围',onClick:()=>emit('update:formattedValue',null)}),
    ]),
  })}
})
let app:App|undefined
let root:HTMLDivElement
const record:ExecutionRecord={
  id:'b2d556f1-5528-4b94-b302-e73faef5ed65',at:'2026-11-03T00:00:00Z',
  role:{rid:7,serverId:'ns_300',name:'Fixture',level:67},generation:1,
  results:[{task:'goldtouch',kind:'failed',done:1,detail:'第二次结果未知，未重发'}],
  remaining:['mail'],stopReason:'第二次结果未知，未重发',resourcesQueried:0,
}
function mount() {
  root=document.createElement('div');document.body.append(root)
  app=createApp(ExecutionHistory);app.mount(root)
}
async function settle() {
  for(let i=0;i<4;i++) {await Promise.resolve();await nextTick()}
}
beforeEach(()=>{native.enabled=true;native.invoke.mockReset()})
afterEach(()=>{app?.unmount();app=undefined;root?.remove();document.querySelectorAll('.n-drawer-container').forEach(node=>node.remove())})
describe('persistent execution history',()=>{
  it('resets the page on date selection and applies the range to exact ID reads',async()=>{
    native.invoke.mockResolvedValue({rows:[record],total:41})
    mount();await settle()
    const go=(n:string)=>[...root.querySelectorAll<HTMLElement>('.n-pagination-item')].find(el=>el.textContent?.trim()===n)!.click()
    go('2');await settle()
    expect(native.invoke.mock.calls.at(-1)?.[1].query.offset).toBe(20)
    root.querySelector<HTMLButtonElement>('[aria-label="选择日期范围"]')!.click();await settle()
    const dates={dateFrom:'2026-11-02',dateTo:'2026-11-03'}
    expect(native.invoke.mock.calls.at(-1)?.[1].query).toMatchObject({offset:0,...dates})
    root.querySelector<HTMLInputElement>('input[type="radio"][value="id"]')!.click();await settle()
    const input=root.querySelector<HTMLInputElement>('input[placeholder="输入执行编号"]')!
    input.value=record.id;input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    native.invoke.mockResolvedValue(record)
    root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    expect(native.invoke.mock.calls.at(-1)).toEqual(['execution_history_record',{id:record.id,...dates}])
    root.querySelector<HTMLButtonElement>('[aria-label="清空日期范围"]')!.click();await settle()
    expect(native.invoke.mock.calls.at(-1)).toEqual(['execution_history_record',{id:record.id}])
  })
  it('keeps a skipped or remaining-only original record in the exact-ID unfinished filter',async()=>{
    native.invoke.mockResolvedValueOnce({rows:[],total:0})
    mount();await settle()
    root.querySelector<HTMLInputElement>('input[type="radio"][value="id"]')!.click();await settle()
    root.querySelector<HTMLElement>('[role="checkbox"]')!.click();await settle()
    const input=root.querySelector<HTMLInputElement>('input[placeholder="输入执行编号"]')!
    input.value=record.id;input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    for(const [kind,left,visible] of [['skipped',0,'未执行'],['queried',2,'有未完成'],['queried',0,'']] as const) {
      native.invoke.mockResolvedValueOnce({...record,stopReason:null,remaining:[],results:[
        {task:'goldtouch',kind,done:0,remainingRewards:left,detail:'原结果'},
      ]})
      root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
      if(visible){expect(root.textContent).toContain('Fixture');expect(root.textContent).toContain(visible)}
      else expect(root.textContent).not.toContain('Fixture')
    }
  })
  it('separates original uncertain writes from pending local bookkeeping and pre-task failures',async()=>{
    const partial={...record,remaining:[],results:[{...record.results[0],detail:'已确认的前一项'}],stopReason:null,
      verification:[{task:'goldtouch',writeResultUnknown:true,mirrorFinalizationPending:false}]}
    const mirror={...partial,id:'mirror',role:{...record.role,name:'Mirror'},results:[
      {task:'giftcode',kind:'failed',done:0,detail:'本地镜像收尾中'}],
      verification:[{task:'giftcode',writeResultUnknown:false,mirrorFinalizationPending:true}]}
    const idle={...record,id:'preflight',role:{...record.role,name:'Preflight'},results:[],stopReason:'任务开始前已停止'}
    native.invoke.mockResolvedValueOnce({rows:[partial,mirror,idle],total:3})
    mount();await settle()
    expect(root.textContent).toContain('结果待核实');expect(root.textContent).toContain('本地记录待核实')
    expect(root.textContent).toContain('无任务结果');expect(root.textContent).not.toContain('資源面板')
    root.querySelector<HTMLButtonElement>('button[aria-label="查看Fixture执行记录"]')!.click();await settle()
    expect(document.body.textContent).toContain('原操作结果待核实')
    expect(document.body.textContent).toContain('已确认 1 项')
    expect(native.invoke.mock.calls.map(c=>c[0])).toEqual(['execution_history'])
  })
  it('finds the original run by ID and never falls back to a similarly named role',async()=>{
    native.invoke.mockResolvedValueOnce({rows:[],total:0})
    mount();await settle()
    root.querySelector<HTMLInputElement>('input[type="radio"][value="id"]')!.click();await settle()
    const input=root.querySelector<HTMLInputElement>('input[placeholder="输入执行编号"]')!
    input.value=record.id;input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    native.invoke.mockResolvedValueOnce(record)
    root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    expect(root.textContent).toContain('Fixture')
    expect(native.invoke.mock.calls.at(-1)).toEqual(['execution_history_record',{id:record.id}])
    native.invoke.mockResolvedValueOnce(null)
    root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    expect(root.textContent).not.toContain('Fixture')
    expect(native.invoke.mock.calls.map(c=>c[0])).toEqual(['execution_history','execution_history_record','execution_history_record'])
  })
  it('removes the original role rows and open detail immediately when another role is submitted, including on failure',async()=>{
    native.invoke.mockResolvedValueOnce({rows:[record],total:1})
    let reject!:(cause:string)=>void
    native.invoke.mockReturnValueOnce(new Promise((_,no)=>reject=no))
    mount();await settle()
    const original=root.querySelector<HTMLButtonElement>('button[aria-label="查看Fixture执行记录"]')!
    original.click();await settle();expect(document.body.textContent).toContain('第二次结果未知，未重发')
    const input=root.querySelector<HTMLInputElement>('input[placeholder="搜索角色"]')!
    input.value='另一个角色';input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    expect(root.textContent).not.toContain('Fixture')
    original.click();await settle()
    expect(document.body.textContent).not.toContain('第二次结果未知，未重发')
    reject('读取失败');await settle();expect(root.querySelector('[role="alert"]')?.textContent).toContain('读取失败')
    expect(document.body.textContent).not.toContain('第二次结果未知，未重发')
  })
  it('returns to a valid page when the old last page disappears and restarts edited filters on the first page',async()=>{
    native.invoke.mockResolvedValue({rows:[record],total:51})
    mount();await settle()
    const go=(n:string)=>[...root.querySelectorAll<HTMLElement>('.n-pagination-item')].find(el=>el.textContent?.trim()===n)!.click()
    native.invoke.mockResolvedValueOnce({rows:[],total:21}).mockResolvedValueOnce({rows:[record],total:21})
    go('3');await settle()
    expect(native.invoke.mock.calls.map(c=>c[1].query.offset)).toEqual([0,40,20])
    expect(root.textContent).toContain('Fixture')
    const input=root.querySelector<HTMLInputElement>('input[placeholder="搜索角色"]')!
    input.value='另一角色';input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    root.querySelector<HTMLButtonElement>('button[aria-label="刷新执行历史"]')!.click();await settle()
    expect(native.invoke.mock.calls.at(-1)?.[1].query).toMatchObject({offset:0,role:'另一角色'})
  })
  it('a late reply to a previous role search cannot remove or replace the newer role page',async()=>{
    let finish!:(value:unknown)=>void
    native.invoke.mockReturnValueOnce(new Promise(resolve=>finish=resolve)).mockResolvedValueOnce({
      rows:[{...record,id:'new-id',role:{...record.role,rid:8,name:'新角色'}}],total:1,
    })
    mount();await settle()
    const input=root.querySelector<HTMLInputElement>('input[placeholder="搜索角色"]')!
    input.value='新角色';input.dispatchEvent(new Event('input',{bubbles:true}));await settle()
    root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
    finish({rows:[record],total:1});await settle()
    expect(root.textContent).toContain('新角色');expect(root.textContent).not.toContain('Fixture')
  })
  it('loads stored partial results and opens their unresolved details without a retry action',async()=>{
    native.invoke.mockResolvedValue({rows:[record],total:1})
    mount();await settle()
    expect(root.textContent).toContain('Fixture')
    expect(root.textContent).toContain('有未完成')
    root.querySelector<HTMLButtonElement>('button[aria-label="查看Fixture执行记录"]')!.click()
    await settle()
    const text=document.body.textContent || ''
    expect(text).toContain('第二次结果未知，未重发')
    expect(text).toContain('已确认 1 项')
    expect(text).toContain('未执行：')
    expect(document.querySelector('.history-steps')).toBeNull()
    expect(text).not.toContain('重试')
    expect(native.invoke.mock.calls.map(call=>call[0])).toEqual(['execution_history'])
  })
  it('shows the saved daily steps in order for the selected original run without mixing same-name roles',async()=>{
    const first:ExecutionRecord={...record,results:[
      {task:'goldtouch',kind:'pending',done:0,remainingRewards:1,detail:'该角色的原尝试待核实'},
    ],steps:[
      {task:'goldtouch',phase:'started',detail:'开始检查免费次数'},
      {task:'goldtouch',phase:'pending',detail:'原回包未到，未重发'},
    ]}
    const second:ExecutionRecord={...record,id:'second-id',role:{...record.role,rid:8,serverId:'ns_301'},
      steps:[{task:'mail',phase:'completed',detail:'另一角色已收取邮件'}]}
    native.invoke.mockResolvedValueOnce({rows:[first,second],total:2})
    mount();await settle()
    const buttons=root.querySelectorAll<HTMLButtonElement>('button[aria-label="查看Fixture执行记录"]')
    buttons[0]!.click();await settle()
    const details=document.querySelector<HTMLDetailsElement>('.history-steps')!
    expect(details.querySelector('summary')?.textContent).toBe('执行步骤（2）')
    expect([...details.querySelectorAll('strong')].map(el=>el.textContent)).toEqual([
      '每日點金 · 开始', '每日點金 · 待核实',
    ])
    expect([...details.querySelectorAll('li p')].map(el=>el.textContent)).toEqual([
      '开始检查免费次数', '原回包未到，未重发',
    ])
    expect(document.querySelector('.history-remaining')?.textContent).toContain('未结清：')
    expect(document.querySelector('.task-outcome')?.textContent).not.toContain('待领取')
    expect(document.body.textContent).not.toContain('另一角色已收取邮件')
    buttons[1]!.click();await settle()
    expect(document.querySelector('.history-steps li')?.textContent).toContain('另一角色已收取邮件')
    expect(document.body.textContent).not.toContain('原回包未到，未重发')
    expect(native.invoke.mock.calls.map(call=>call[0])).toEqual(['execution_history'])
  })
  it('shows selected-task steps without replacing the original claim and remaining labels',async()=>{
    const row:ExecutionRecord={...record,stepSource:'selectedTasks',results:[
      {task:'feat',kind:'pending',done:0,remainingRewards:2,detail:'还有两项奖励可领'},
    ],steps:[
      {task:'feat',phase:'started',detail:'开始执行'},
      {task:'feat',phase:'deferred',detail:'还有两项奖励可领'},
    ]}
    native.invoke.mockResolvedValueOnce({rows:[row],total:1})
    mount();await settle()
    root.querySelector<HTMLButtonElement>('button[aria-label="查看Fixture执行记录"]')!.click()
    await settle()
    expect(document.querySelector('.history-steps summary')?.textContent).toBe('执行步骤（2）')
    expect(document.querySelector('.history-remaining')?.textContent).toContain('未执行：')
    expect(document.querySelector('.task-outcome')?.textContent).toContain('待领取 2 项')
  })
  it('filters details without losing the original pending outcomes or confirmed partial results',async()=>{
    const row:ExecutionRecord={...record,remaining:['mail'],stopReason:null,stepSource:'selectedTasks',results:[
      {task:'donate',kind:'completed',done:1,detail:'独立完成的项目'},
      {task:'dispatch',kind:'completed',done:1,detail:'第一单已确认'},
      {task:'feat',kind:'queried',done:0,remainingRewards:2,detail:'还有两项奖励可领'},
      {task:'goldtouch',kind:'queried',done:0,detail:'原状态查询',
        observations:[{label:'点金',state:'failed',detail:'实际读回异常'}]},
    ],verification:[{task:'dispatch',writeResultUnknown:true,mirrorFinalizationPending:false}],steps:[
      {task:'donate',phase:'completed',detail:'已完成公会捐献'},
      {task:'dispatch',phase:'pending',detail:'第二单结果待核实'},
    ]}
    const other:ExecutionRecord={...record,id:'another-id',role:{...record.role,rid:8},results:[
      {task:'donate',kind:'completed',done:2,detail:'另一角色的结果'},
    ],remaining:[],stopReason:null}
    native.invoke.mockResolvedValueOnce({rows:[row,other],total:2})
    mount();await settle()
    const buttons=root.querySelectorAll<HTMLButtonElement>('button[aria-label="查看Fixture执行记录"]')
    buttons[0]!.click();await settle()
    const switchTo=async(mode:string)=>{
      document.querySelector<HTMLInputElement>(`[aria-label="执行明细筛选"] input[value="${mode}"]`)!.click()
      await settle()
    }
    await switchTo('issues')
    expect(document.body.textContent).not.toContain('独立完成的项目')
    expect(document.querySelector('.history-steps summary')?.textContent).toBe('执行步骤（1）')
    expect(document.querySelector('.history-steps li')?.textContent).toContain('第二单结果待核实')
    expect(document.body.textContent).toContain('原操作结果待核实')
    expect(document.body.textContent).toContain('未执行：')
    const outcomes=[...document.querySelectorAll('.task-outcome')].map(node=>node.textContent)
    expect(outcomes).toHaveLength(3)
    expect(outcomes[0]).toContain('已确认 1 项')
    expect(outcomes[1]).toContain('待领取 2 项')
    expect(outcomes[2]).toContain('实际读回异常')
    await switchTo('all')
    expect(document.querySelector('.history-steps summary')?.textContent).toBe('执行步骤（2）')
    expect(document.body.textContent).toContain('独立完成的项目')
    await switchTo('issues')
    buttons[1]!.click();await settle()
    expect(document.body.textContent).toContain('另一角色的结果')
    expect(document.body.textContent).not.toContain('第二单结果待核实')
    await switchTo('issues')
    expect(document.body.textContent).toContain('暂无异常或待办')
    expect(document.body.textContent).not.toContain('另一角色的结果')
    expect(native.invoke.mock.calls.map(call=>call[0])).toEqual(['execution_history'])
  })
  it('identifies saved maintenance separately and retains unresolved dispatch steps and receipts',async()=>{
    const row:ExecutionRecord={...record,caretakerMaintenance:true,remaining:['dispatch'],results:[
      {task:'dispatch',kind:'pending',done:1,detail:'前一单已确认入账，第二单待核实'},
    ],verification:[{task:'dispatch',writeResultUnknown:true,mirrorFinalizationPending:false}],steps:[
      {task:'dispatch',phase:'completed',detail:'已确认第一单'},
      {task:'dispatch',phase:'pending',detail:'第二单未重发'},
    ]}
    native.invoke.mockResolvedValueOnce({rows:[row],total:1})
    mount();await settle()
    root.querySelector<HTMLButtonElement>('button[aria-label="查看Fixture执行记录"]')!.click();await settle()
    expect(document.body.textContent).toContain('来源托管维护')
    expect(document.body.textContent).toContain('原操作结果待核实')
    expect(document.body.textContent).toContain('未结清：')
    expect([...document.querySelectorAll('.history-steps li p')].map(el=>el.textContent)).toEqual(['已确认第一单','第二单未重发'])
    expect(document.querySelector('.task-outcome')?.textContent).toContain('待核实')
    expect(native.invoke.mock.calls.map(call=>call[0])).toEqual(['execution_history'])
  })
  it('filters by explicit role query and resets the requested page',async()=>{
    native.invoke.mockResolvedValue({rows:[],total:0})
    mount();await settle()
    const input=root.querySelector<HTMLInputElement>('input[placeholder="搜索角色"]')!
    input.value='言言';input.dispatchEvent(new Event('input',{bubbles:true}))
    root.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}))
    await settle()
    expect(native.invoke.mock.calls.at(-1)).toEqual(['execution_history',{
      query:{offset:0,limit:20,role:'言言',issuesOnly:false},
    }])
  })
  it('read failures are shown instead of retaining a stale successful table',async()=>{
    native.invoke.mockResolvedValueOnce({rows:[record],total:1})
    mount();await settle()
    native.invoke.mockRejectedValueOnce('执行历史无法读取')
    root.querySelector<HTMLButtonElement>('button[aria-label="刷新执行历史"]')!.click()
    await settle()
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('无法读取')
    expect(root.textContent).not.toContain('Fixture')
  })
  it('browser preview never reads local histories',async()=>{
    native.enabled=false;mount();await settle()
    expect(native.invoke).not.toHaveBeenCalled()
    expect(root.textContent).toContain('暂无匹配记录')
  })
})
