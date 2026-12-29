import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, h, nextTick, ref, type App } from 'vue'
import AccountBatch from './components/AccountBatch.vue'
import { accountBatchIssue, batchState, batchBusy, batchError, refreshBatch, startBatch, startManualDailyBatch } from './batch'
import { accountStore } from './accounts'
import { settingsLoaded, settingsState } from './settings'
import type { AccountBatchRow, AccountBatchSnapshot, ExecutionRecord, SavedAccount } from './types'
const native=vi.hoisted(()=>({value:true,invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>native.value,invoke:native.invoke}))
const empty:AccountBatchSnapshot={runId:null,mode:null,active:false,stopping:false,holdsSessions:false,concurrency:12,keys:[],rows:[]}
const account:SavedAccount={id:'fixture-id',account:'fixture',channel:'gjx',note:'',enabled:true,hasPassword:true,primaryRole:{rid:7,serverId:'ns_300',name:'Fixture'}}
let app:App|undefined
let root:HTMLDivElement
async function settle(){await Promise.resolve();await nextTick();await Promise.resolve();await nextTick()}
function mount(tasks=['resources'], extra: { manualDaily?: boolean; dailyRefresh?: boolean; startBlocked?: boolean } = {}) {
  root=document.createElement('div');document.body.append(root)
  app=createApp(AccountBatch,{selected:['fixture-id'],tasks,enabledTasks:['resources','gapscan','helper'],...extra});app.mount(root)
}
async function click(text:string){
  const button=[...root.querySelectorAll('button')].find(button=>button.textContent?.trim()===text)!
  expect(button).toBeDefined();button.click();await settle()
}
beforeEach(()=>{
  native.value=true;native.invoke.mockReset();native.invoke.mockResolvedValue(structuredClone(empty))
  batchState.value=structuredClone(empty);batchBusy.value=false;batchError.value=''
  accountStore.value={revision:'accounts-revision',accounts:[structuredClone(account)]}
  settingsLoaded.value=true;settingsState.value.revision='settings-revision';settingsState.value.batchConcurrency=12;settingsState.value.care.concurrency=5
})
afterEach(()=>{app?.unmount();app=undefined;root?.remove();document.querySelectorAll('.n-drawer-container').forEach(node=>node.remove())})
describe('explicit account batch',()=>{
  it('blocks all new batch modes while maintenance denies starts but keeps stop available', async () => {
    mount(['resources'], { manualDaily:true, startBlocked:true })
    await click('登录所选账号')
    await click('执行所选任务')
    await click('执行所选账号')
    await click('批量日常')
    expect(native.invoke).not.toHaveBeenCalled()
    batchState.value={...empty,runId:'prior-owner',mode:'tasks',active:true}
    await settle()
    await click('停止批次')
    expect(native.invoke.mock.calls[0]).toEqual(['stop_account_batch',{runId:'prior-owner'}])
  })
  it('defaults to twelve and login-only without starting any connection on mount',async()=>{
    delete settingsState.value.batchConcurrency
    mount(['sign','recruit']);await settle()
    expect(root.textContent).toContain('仅登录')
    expect(root.querySelector<HTMLInputElement>('input[aria-label="多账号并发数"]')?.value || root.querySelector<HTMLInputElement>('input')?.value).toBe('12')
    expect(native.invoke).not.toHaveBeenCalled()
    await click('登录所选账号')
    const call=native.invoke.mock.calls.find(call=>call[0]==='start_account_batch')!
    expect(call[1].input).toEqual({ids:['fixture-id'],accountRevision:'accounts-revision',settingsRevision:'settings-revision',mode:'loginOnly',concurrency:12,keys:[]})
  })
  it('rejects unmigrated task mixtures and sends an explicit runnable plan',async()=>{
    mount(['resources','recruit']);await click('执行所选任务')
    expect(root.textContent).toContain('所选含待迁移任务')
    await click('执行所选账号')
    expect(native.invoke).not.toHaveBeenCalled()
    app!.unmount();app=undefined;root.remove()
    mount(['resources']);await click('执行所选任务');await click('执行所选账号')
    expect(native.invoke.mock.calls.find(call=>call[0]==='start_account_batch')![1].input.keys).toEqual(['resources'])
  })
  it('sends a paid batch only after confirming its preview and cannot submit twice', async () => {
    settingsState.value.batchConcurrency = 4
    native.invoke.mockImplementation(async (name: string) => name === 'preview_manual_task_spending'
      ? { items: [{ key: 'helper', estimatedDiamonds: null }], token: 'batch-preview' } : structuredClone(empty))
    mount(['helper'])
    await click('执行所选任务'); await click('执行所选账号')
    expect(native.invoke.mock.calls).toEqual([
      ['preview_manual_task_spending', { input: { kind: 'batch', ids: ['fixture-id'], keys: ['helper'], accountRevision: 'accounts-revision', settingsRevision: 'settings-revision', concurrency: 4 } }],
    ])
    const approve = [...document.querySelectorAll('button')].find(node => node.textContent?.trim() === '确认消费并执行')!
    expect(approve).toBeDefined()
    approve.click(); approve.click(); await settle()
    expect(native.invoke.mock.calls.filter(([name]) => name === 'start_account_batch')).toEqual([
      ['start_account_batch', { input: { ids: ['fixture-id'], keys: ['helper'], mode: 'tasks', accountRevision: 'accounts-revision', settingsRevision: 'settings-revision', concurrency: 4, spendToken: 'batch-preview' } }],
    ])
  })
  it('revokes a pending paid batch when the saved account roster changes', async () => {
    native.invoke.mockResolvedValue({ items: [{ key: 'helper', estimatedDiamonds: null }], token: 'batch-preview' })
    mount(['helper'])
    await click('执行所选任务'); await click('执行所选账号')
    const approve = [...document.querySelectorAll('button')].find(node => node.textContent?.trim() === '确认消费并执行')!
    expect(approve).toBeDefined()
    accountStore.value = { ...accountStore.value, revision: 'new-accounts' }
    approve.click(); await settle()
    expect(native.invoke.mock.calls.every(([name]) => name === 'preview_manual_task_spending')).toBe(true)
  })
  it('uses the saved concurrency when the account page opened before preferences loaded',async()=>{
    settingsLoaded.value=false;mount();await click('登录所选账号')
    expect(native.invoke).not.toHaveBeenCalled()
    settingsState.value.batchConcurrency=2;settingsLoaded.value=true;await settle()
    await click('登录所选账号')
    expect(native.invoke.mock.calls.find(([name])=>name==='start_account_batch')?.[1].input.concurrency).toBe(2)
  })
  it('keeps the manually entered concurrency for this batch across settings refreshes',async()=>{
    mount();await settle()
    const field=root.querySelector<HTMLInputElement>('input')!
    field.value='3';field.dispatchEvent(new Event('input',{bubbles:true}));field.dispatchEvent(new Event('change',{bubbles:true}));field.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}));await settle()
    settingsState.value.batchConcurrency=2;await settle();await click('登录所选账号')
    expect(native.invoke.mock.calls.find(([name])=>name==='start_account_batch')?.[1].input.concurrency).toBe(3)
  })
  it('retains the concurrency draft after leaving and returning to the same app account page',async()=>{
    const visible=ref(true)
    root=document.createElement('div');document.body.append(root)
    app=createApp({render:()=>visible.value ? h(AccountBatch,{selected:[account.id],tasks:['resources'],enabledTasks:['resources']}) : null})
    app.mount(root);await settle()
    const field=root.querySelector<HTMLInputElement>('input')!
    field.value='5';field.dispatchEvent(new Event('input',{bubbles:true}));field.dispatchEvent(new Event('change',{bubbles:true}));field.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}));await settle()
    visible.value=false;await settle()
    expect(root.querySelector('input')).toBeNull()
    visible.value=true;await settle()
    expect(root.querySelector<HTMLInputElement>('input')?.value).toBe('5')
    expect(settingsState.value.batchConcurrency).toBe(12)
    expect(native.invoke).not.toHaveBeenCalled()
    await click('登录所选账号')
    expect(native.invoke.mock.calls.find(([name])=>name==='start_account_batch')?.[1].input.concurrency).toBe(5)
  })
  it('requires saved enabled accounts and exact role bindings',()=>{
    expect(accountBatchIssue([account],[])).toContain('未选择')
    expect(accountBatchIssue([account],['missing'])).toContain('变化')
    expect(accountBatchIssue([{...account,enabled:false}],['fixture-id'])).toContain('停用')
    expect(accountBatchIssue([{...account,hasPassword:false}],['fixture-id'])).toContain('密码')
    expect(accountBatchIssue([{...account,primaryRole:null}],['fixture-id'])).toContain('未绑定')
    expect(accountBatchIssue([account],['fixture-id','fixture-id'])).toContain('重复')
    expect(accountBatchIssue([account],['fixture-id'])).toBe('')
  })
  it('adopts the legacy enabled roster without starting a batch or changing accounts', async () => {
    const second = { ...structuredClone(account), id: 'second', account: 'second',
      primaryRole: { ...account.primaryRole!, rid: 8 } }
    const disabled = { ...structuredClone(account), id: 'disabled', account: 'disabled', enabled: false }
    const duplicate = { ...structuredClone(account), id: 'duplicate', channel: 'h365' as const }
    accountStore.value.accounts = [account, disabled, duplicate, second]
    const selected = ref<string[]>([])
    root = document.createElement('div'); document.body.append(root)
    app = createApp({ render: () => h(AccountBatch, {
      selected: selected.value, tasks: ['resources'], enabledTasks: ['resources'],
      onSelection: (ids: string[]) => { selected.value = ids },
    }) })
    app.mount(root); await settle()
    await click('登录所选账号')
    expect(native.invoke).not.toHaveBeenCalled()
    await click('选用已启用账号')
    expect(selected.value).toEqual([account.id, second.id])
    expect(native.invoke).not.toHaveBeenCalled()
    expect(accountStore.value.accounts).toEqual([account, disabled, duplicate, second])
    await click('执行所选任务'); await click('执行所选账号')
    expect(native.invoke.mock.calls.find(([name]) => name === 'start_account_batch')?.[1].input.ids)
      .toEqual([account.id, second.id])
  })
  it('holds controls while stopping and shows failures without claiming all accounts succeeded',async()=>{
    batchState.value={...structuredClone(empty),runId:'run',mode:'tasks',active:true,stopping:true,rows:[{
      id:'fixture-id',account:'fixture',channel:'gjx',role:account.primaryRole!,status:'failed',phase:'idle',connected:false,detail:'原操作待核实',
      results:[{task:'gapscan',kind:'failed',done:0,detail:'查询中断'}],remaining:['resources'],historyId:'history-id',historyError:null,resourcesQueried:0,
    }]}
    mount();await settle()
    expect(root.textContent).toContain('正在收尾');expect(root.textContent).toContain('原操作待核实')
    const stop=[...root.querySelectorAll('button')].find(button=>button.textContent?.trim()==='正在收尾')!
    expect(stop.disabled).toBe(true)
    expect(root.textContent).not.toContain('全部完成')
    expect(native.invoke).not.toHaveBeenCalled()
  })
  it('refuses aliases of the same bound role before IPC but accepts equal names or RIDs on another server',async()=>{
    const alias={...account,id:'alias',account:'another-login',primaryRole:{...account.primaryRole!,name:'另一个备注名'}}
    accountStore.value.accounts=[account,alias]
    root=document.createElement('div');document.body.append(root)
    app=createApp(AccountBatch,{selected:[account.id,alias.id],tasks:[],enabledTasks:[]});app.mount(root);await settle()
    expect(root.textContent).toContain('绑定了同一角色')
    await click('登录所选账号');expect(native.invoke).not.toHaveBeenCalled()
    alias.primaryRole={...account.primaryRole!,serverId:'ns_301'}
    expect(accountBatchIssue([account,alias],[account.id,alias.id])).toBe('')
  })
  it('does not let an older polling result overwrite a new start',async()=>{
    const polls:((snapshot:AccountBatchSnapshot)=>void)[]=[]
    native.invoke.mockImplementation(command=>{
      if(command==='account_batch_snapshot')return new Promise<AccountBatchSnapshot>(resolve=>polls.push(resolve))
      return Promise.resolve('new')
    })
    const poll=refreshBatch()
    const start=startBatch(['fixture-id'],'a','s','loginOnly',12,[])
    await Promise.resolve()
    // The explicit command asks for a fresh snapshot even if the old poll is still pending.
    const current={...structuredClone(empty),runId:'new',active:true}
    expect(polls).toHaveLength(2)
    polls[1]!(current);await start
    polls[0]!(structuredClone(empty));await poll
    expect(batchState.value.runId).toBe('new')
  })
  it('retains an explicit start error and never retries the start command',async()=>{
    native.invoke.mockImplementation(command=>command==='start_account_batch'?Promise.reject('旧版操作待核实'):Promise.resolve(structuredClone(empty)))
    await startBatch(['fixture-id'],'a','s','tasks',12,['resources'])
    expect(batchError.value).toBe('旧版操作待核实')
    expect(native.invoke.mock.calls.filter(call=>call[0]==='start_account_batch')).toHaveLength(1)
    expect(batchBusy.value).toBe(false)
  })
  it('shows the selected task steps before settlement and keeps unreached tasks separate',async()=>{
    const started:AccountBatchRow = {
      id:account.id,account:account.account,channel:account.channel,role:account.primaryRole!,
      status:'running',phase:'runningTask',connected:true,detail:'执行中',results:[],
      steps:[{task:'sign',phase:'started',detail:'签到已开始'}],
      remaining:['sign','resources'],historyId:null,historyError:null,resourcesQueried:0,
    }
    const running:AccountBatchSnapshot = {...empty,runId:'selected-run',mode:'tasks',active:true,keys:['sign','resources'],rows:[started]}
    batchState.value=running
    mount();await settle()
    expect(root.querySelector('.batch-detail')?.textContent).toBe('正在执行：每日簽到')
    root.querySelector<HTMLButtonElement>('[aria-label="查看Fixture执行结果"]')!.click()
    await settle()
    const drawer=()=>document.querySelector('.n-drawer-content')
    const steps=()=>[...document.querySelectorAll('.batch-steps li')].map(node=>node.querySelector('p')?.textContent)
    expect(steps()).toEqual(['签到已开始'])
    expect(drawer()?.textContent).not.toContain('结果待核实')
    expect(drawer()?.querySelector('.history-remaining')).toBeNull()

    const pending:AccountBatchRow = {
      ...started,status:'pending',detail:'签到结果待核实',historyId:'selected-history',
      steps:[...started.steps!,{task:'sign',phase:'pending',detail:'签到回包超时'}],
      results:[{task:'sign',kind:'deferred',done:0,detail:'签到回包超时'}],remaining:['resources'],
    }
    native.invoke.mockResolvedValueOnce({...running,active:false,rows:[pending]})
    await refreshBatch();await settle()
    expect(root.querySelector('.batch-detail')?.textContent).toBe('签到结果待核实')
    expect(steps()).toEqual(['签到已开始','签到回包超时'])
    expect(drawer()?.textContent).toContain('结果待核实')
    expect(drawer()?.querySelector('.history-remaining')?.textContent).toMatch(/^未执行：.+$/)
    expect(native.invoke.mock.calls.map(([name])=>name)).toEqual(['account_batch_snapshot'])
  })
})

describe('batch history lookup', () => {
  const bound = account.primaryRole!
  const saved: ExecutionRecord = {
    id: 'saved-run-a', at: '2026-11-21T00:00:00Z', role: { ...bound, level: 90 }, generation: 1,
    results: [], remaining: ['resources'], stopReason: null, resourcesQueried: 0, stepSource: 'selectedTasks',
    steps: [{ task: 'dispatch', phase: 'pending', detail: '持久收据尚未确认' }],
    verification: [{ task: 'dispatch', writeResultUnknown: true, mirrorFinalizationPending: false }],
  }
  const row: AccountBatchRow = {
    id: account.id, account: account.account, channel: account.channel, role: bound,
    status: 'pending', phase: 'idle', connected: false, detail: '当前批次快照',
    results: [], remaining: [], historyId: saved.id, historyError: null, resourcesQueried: 0,
  }
  const snapshot: AccountBatchSnapshot = { ...empty, runId: 'batch-a', mode: 'tasks', rows: [row] }
  const panel = () => document.querySelector('[aria-label="原执行记录"]')
  const historyButton = (text = '查看原执行记录') =>
    [...panel()!.querySelectorAll('button')].find(button => button.textContent?.trim() === text)!
  async function open() {
    root.querySelector<HTMLButtonElement>('[aria-label="查看Fixture执行结果"]')!.click()
    await settle()
  }

  it('reads the original storage by ID, keeps pending evidence distinct, and never starts a task', async () => {
    batchState.value = snapshot
    native.invoke.mockResolvedValueOnce(saved)
    mount(); await settle(); await open()
    expect(native.invoke).not.toHaveBeenCalled()
    historyButton().click(); await settle()
    expect(native.invoke.mock.calls).toEqual([['execution_history_record', { id: saved.id }]])
    expect(panel()?.textContent).toContain(saved.id)
    expect(panel()?.textContent).toContain('原操作结果待核实')
    expect(panel()?.textContent).not.toContain('本地记录待核实')
    expect(panel()?.textContent).toContain('持久收据尚未确认')
    historyButton('返回批次结果').click(); await settle()
    expect(panel()?.textContent).not.toContain('持久收据尚未确认')
  })

  it('refuses a matching history ID for a same-name role on another server', async () => {
    batchState.value = snapshot
    native.invoke.mockResolvedValueOnce({ ...saved, role: { ...saved.role, serverId: 'ns_301' } })
    mount(); await settle(); await open()
    historyButton().click(); await settle()
    expect(panel()?.querySelector('[role="alert"]')?.textContent).toContain('执行记录与原编号或角色不符')
    expect(panel()?.textContent).not.toContain('持久收据尚未确认')
  })

  it('discards a delayed history reply when a new run reuses the same account', async () => {
    let complete!: (record: ExecutionRecord) => void
    native.invoke.mockImplementationOnce(() => new Promise(resolve => { complete = resolve }))
    batchState.value = snapshot
    mount(); await settle(); await open()
    historyButton().click(); await settle()
    batchState.value = { ...snapshot, runId: 'batch-b', rows: [{ ...row, historyId: 'saved-run-b' }] }
    await settle(); await open()
    complete(saved); await settle()
    expect(panel()?.textContent).not.toContain('持久收据尚未确认')
    native.invoke.mockResolvedValueOnce({ ...saved, id: 'saved-run-b', verification: [], steps: [] })
    historyButton().click(); await settle()
    expect(native.invoke.mock.calls).toEqual([
      ['execution_history_record', { id: saved.id }], ['execution_history_record', { id: 'saved-run-b' }],
    ])
    expect(panel()?.textContent).toContain('saved-run-b')
  })
})

describe('manual daily batch',()=>{
  const modal = () => document.querySelector<HTMLElement>('.account-editor')
  const confirmation = () => [...(modal()?.querySelectorAll('button') || [])].find(button => button.textContent?.trim() === '开始批量日常')
  const row: AccountBatchRow = {
    id: account.id, account: account.account, channel: account.channel, role: account.primaryRole!,
    status: 'running', phase: 'runningTask', connected: true, detail: '执行中',
    results: [], remaining: [], historyId: null, historyError: null, resourcesQueried: 0,
  }
  const dailySnapshot = (runId:string, rows:AccountBatchRow[]):AccountBatchSnapshot => ({
    ...empty, runId, rows, mode:'manualDaily', active:true,
  })
  const stepItems = () => [...document.querySelectorAll('.batch-steps li')]
  const drawer = () => document.querySelector('.n-drawer-content')
  async function openRole(index=0) {
    root.querySelectorAll<HTMLButtonElement>('[aria-label="查看Fixture执行结果"]')[index]!.click()
    await settle()
  }
  it('confirms all enabled saved names once, independent of selection, and sends the native revisions',async()=>{
    const hidden = { ...account, id: 'hidden-id', account: 'other-fixture', primaryRole: { ...account.primaryRole!, rid: 8, name: 'Hidden fixture' } }
    const duplicate = { ...account, id: 'duplicate-id', channel: 'h365' as const, primaryRole: { ...account.primaryRole!, rid: 9, name: 'Duplicate fixture' } }
    const disabled = { ...account, id: 'disabled-id', account: 'disabled-fixture', enabled: false, primaryRole: { ...account.primaryRole!, rid: 10, name: 'Disabled fixture' } }
    accountStore.value.accounts = [account, duplicate, hidden, disabled]
    settingsState.value.batchConcurrency = 3
    mount(['unmigrated'], { manualDaily: true, dailyRefresh: true })
    await click('批量日常')
    expect(modal()?.textContent).toContain('2 个启用账号')
    expect(modal()?.textContent).toContain('并发 3 路')
    expect(modal()?.textContent).toContain('Hidden fixture')
    expect(modal()?.textContent).not.toContain('Duplicate fixture')
    expect(modal()?.textContent).not.toContain('Disabled fixture')
    expect(native.invoke).not.toHaveBeenCalled()
    const checkbox = modal()?.querySelector<HTMLElement>('[role="checkbox"]')!
    expect(checkbox.getAttribute('aria-checked')).toBe('true')
    checkbox.click();await settle()
    confirmation()!.click();confirmation()!.click();await settle()
    expect(native.invoke.mock.calls.filter(([name])=>name==='start_manual_daily_batch')).toEqual([
      ['start_manual_daily_batch',{accountRevision:'accounts-revision',settingsRevision:'settings-revision',dispatchRefreshDiamonds:false,concurrency:3}],
    ])
    expect(native.invoke.mock.calls.some(([name])=>name==='start_account_batch')).toBe(false)
  })
  it('invalidates stale confirmation and blocks an unbound account rather than picking another role',async()=>{
    mount(['resources'],{manualDaily:true})
    await click('批量日常')
    const stale = confirmation()!
    accountStore.value = { revision: 'new-revision', accounts: [{ ...account, primaryRole: null }] }
    stale.click();await settle()
    expect(native.invoke).not.toHaveBeenCalled()
    await click('批量日常')
    expect(modal()?.textContent).toContain('未绑定角色')
    expect(confirmation()?.disabled).toBe(true)
    confirmation()?.click();await settle()
    expect(native.invoke).not.toHaveBeenCalled()
  })
  it('does not let a poll started during admission replace the actual run',async()=>{
    let admit!: (run: string) => void
    const snapshot: AccountBatchSnapshot = { ...empty, runId: 'manual-run', mode: 'manualDaily', active: true }
    native.invoke.mockImplementation(command => command === 'start_manual_daily_batch'
      ? new Promise<string>(resolve => { admit = resolve }) : Promise.resolve(snapshot))
    const start = startManualDailyBatch({ accountRevision: 'a', settingsRevision: 's', dispatchRefreshDiamonds: false, concurrency: 2 })
    await refreshBatch()
    expect(native.invoke.mock.calls.map(([name]) => name)).toEqual(['start_manual_daily_batch'])
    admit('manual-run'); await start
    expect(batchState.value).toEqual(snapshot)
  })
  it('keeps ordered live and final steps for the opened role even when another role has the same name',async()=>{
    const first: AccountBatchRow = { ...row, steps:[{task:'resources',phase:'started',detail:'甲开始'}] }
    const other: AccountBatchRow = { ...row, id:'other-id', role:{...row.role,serverId:'ns_301'},
      steps:[{task:'mail',phase:'started',detail:'乙开始'}] }
    batchState.value = dailySnapshot('run-a',[first,other])
    mount();await settle();await openRole()
    const rowDetails = () => [...root.querySelectorAll('.batch-detail')].map(node => node.textContent)
    expect(rowDetails()).toEqual(['正在执行：資源面板','正在执行：郵件'])
    expect(drawer()?.textContent).toContain('ns_300 · 7')
    expect(stepItems().map(node=>node.querySelector('p')?.textContent)).toEqual(['甲开始'])

    const pending: AccountBatchRow = { ...first, status:'pending', connected:false, historyId:'saved-a',detail:'甲待核实',
      steps:[...first.steps!,{task:'resources',phase:'pending',detail:'甲回包超时'}] }
    const between: AccountBatchRow = { ...other, steps:[...other.steps!,{task:'mail',phase:'completed',detail:'乙完成'}] }
    native.invoke.mockResolvedValueOnce(dailySnapshot('run-a',[between,pending]))
    await refreshBatch();await settle()
    expect(rowDetails()).toEqual(['执行任务','甲待核实'])
    expect(stepItems().map(node=>node.querySelector('p')?.textContent)).toEqual(['甲开始','甲回包超时'])
    expect(stepItems().map(node=>node.querySelector('strong')?.textContent?.split(' · ').at(-1))).toEqual(['开始','待核实'])
    expect(drawer()?.textContent).toContain('结果待核实')
    expect(drawer()?.textContent).not.toContain('乙完成')

    await openRole()
    expect(drawer()?.textContent).toContain('ns_301 · 7')
    expect(stepItems().map(node=>node.querySelector('p')?.textContent)).toEqual(['乙开始','乙完成'])
  })
  it('names a failed task only when its step recorded the same NotSent error', async () => {
    const reason = '发送前角色、时间或活动条件已变化（NotSent）'
    const failed: AccountBatchRow = {
      ...row, status: 'incomplete', connected: false, detail: reason,
      steps: [{ task: 'mail', phase: 'failed', detail: reason }],
    }
    batchState.value = { ...dailySnapshot('run-a', [
      failed,
      { ...failed, id: 'preparation', status: 'failed', steps: [], detail: `日常准备：读取游戏服务器时间失败。 ${reason}` },
      { ...failed, id: 'other', steps: [{ task: 'mail', phase: 'failed', detail: '其他错误' }] },
      { ...failed, id: 'pending', status: 'pending', detail: '有已开始的步骤仍待核实，未继续或重发',
        steps: [{ task: 'mail', phase: 'pending', detail: reason }] },
    ]), active: false }
    mount(); await settle()
    expect([...root.querySelectorAll('.batch-detail')].map(node => node.textContent)).toEqual([
      `郵件：${reason}`,
      `日常准备：读取游戏服务器时间失败。 ${reason}`,
      reason,
      '有已开始的步骤仍待核实，未继续或重发',
    ])
  })
  it('closes details for a replaced batch instead of reopening a reused row ID',async()=>{
    batchState.value = dailySnapshot('run-a',[{...row,steps:[{task:'resources',phase:'started',detail:'仅旧批次'}]}])
    mount();await settle();await openRole()
    expect(stepItems()).toHaveLength(1)
    const oldStyleRow = { ...row, detail:'当前批次暂无步骤' }
    batchState.value = dailySnapshot('run-b',[oldStyleRow])
    await settle()
    expect(stepItems()).toHaveLength(0)
    expect(drawer()?.textContent ?? '').not.toContain(oldStyleRow.detail)
    await openRole()
    expect(drawer()?.textContent).toContain(oldStyleRow.detail)
    expect(stepItems()).toHaveLength(0)
    expect(native.invoke).not.toHaveBeenCalled()
  })
})
