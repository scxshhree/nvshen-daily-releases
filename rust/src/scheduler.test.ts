import { afterEach,beforeEach,expect,it,vi } from 'vitest'
import { createApp,defineComponent,h,nextTick,ref,type App } from 'vue'
import SchedulePanel from './components/SchedulePanel.vue'
import { applyAccountSnapshot } from './accounts'
import type { AccountStoreSnapshot, ExecutionRecord } from './types'
const host=vi.hoisted(()=>({native:true,invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({invoke:host.invoke,isTauri:()=>host.native}))
vi.mock('naive-ui',async importOriginal=>{
 const {NRadioGroup,NRadioButton}=await importOriginal<typeof import('naive-ui')>()
 const box=defineComponent({setup:(_,{slots})=>()=>h('div',slots.default?.())})
 return{NAlert:box,NCard:box,NForm:box,NFormItem:box,NSpace:box,NTag:box,NCheckboxGroup:box,
 NRadioGroup,NRadioButton,
 NCheckbox:defineComponent({props:['checked'],emits:['update:checked'],setup:(p,{emit,slots})=>()=>h('label',[h('input',{type:'checkbox',checked:p.checked,onChange:(e:Event)=>emit('update:checked',(e.target as HTMLInputElement).checked)}),slots.default?.()])}),
 NButton:defineComponent({props:['disabled'],setup:(props,{attrs,slots})=>()=>h('button',{...attrs,disabled:props.disabled},slots.default?.())}),
 NModal:defineComponent({props:['show'],setup:(props,{slots})=>()=>props.show?h('div',{'data-modal':true},slots.default?.()):null}),
 NSwitch:defineComponent({props:['value','disabled'],emits:['update:value'],setup:(props,{emit})=>()=>h('input',{type:'checkbox',checked:props.value,disabled:props.disabled,onChange:(event:Event)=>emit('update:value',(event.target as HTMLInputElement).checked)})}),
 NInput:defineComponent({props:['value'],emits:['update:value'],setup:(props,{emit})=>()=>h('input',{value:props.value,onInput:(event:Event)=>emit('update:value',(event.target as HTMLInputElement).value)})}),
 NInputNumber:defineComponent({props:['value'],setup:props=>()=>h('input',{type:'number',value:props.value})}),
 NSelect:defineComponent({props:{value:null,options:Array,multiple:Boolean},emits:['update:value'],setup:(p,{emit})=>()=>h('select',{
  multiple:p.multiple,onChange:(event:Event)=>{const input=event.target as HTMLSelectElement;emit('update:value',p.multiple?[...input.selectedOptions].map(o=>o.value):input.value)},
 },(p.options as {value:string;label:string}[]|undefined)?.map(o=>h('option',{value:o.value,selected:Array.isArray(p.value)?p.value.includes(o.value):p.value===o.value},o.label)))}),
 }
})
let app:App|undefined,root:HTMLDivElement,view:any,run:Promise<void>|undefined
const migrationBlocked=ref(false)
const profile=()=>({id:'original-plan',name:'Original plan',enabled:true,mode:'interval',time:'08:00',intervalMin:120,days:[0,1,2,3,4,5,6],tasks:['sign'],accountIds:['saved-a'],legacyAccounts:[],timezoneOffsetSeconds:28800,catchUp:true,lastRun:0,lastDate:'',runCount:0,dispatchState:'',nextAt:1794268800,due:true,error:null,targets:[]})
const targets=[{accountId:'saved-a',rid:7,serverId:'ns_300'}]
const savedAccounts:AccountStoreSnapshot={revision:'accounts-a',accounts:[{id:'saved-a',account:'not-logged',channel:'gjx',note:'',enabled:true,hasPassword:true,primaryRole:{name:'Fixture',rid:7,serverId:'ns_300'}}]}
async function settle(){for(let turn=0;turn<12;turn++){await Promise.resolve();await nextTick()}}
function mount(){root=document.createElement('div');document.body.append(root);app=createApp({render:()=>h(SchedulePanel,{migrationBlocked:migrationBlocked.value})});app.mount(root)}
function button(text:string){const found=[...root.querySelectorAll<HTMLButtonElement>('button')].find(row=>row.textContent?.trim()===text);expect(found).toBeDefined();return found!}
function taskSelect(){return root.querySelector<HTMLSelectElement>('select[aria-label="计划任务"]')!}
async function chooseTasks(...keys:string[]){const select=taskSelect();for(const option of select.options)option.selected=keys.includes(option.value);select.dispatchEvent(new Event('change'));await settle()}
function selectedTasks(){return [...taskSelect().selectedOptions].map(option=>option.value)}
const savedTaskLists=()=>host.invoke.mock.calls.filter(call=>call[0]==='scheduler_save').map(call=>call[1].input.profile.tasks)
beforeEach(()=>{host.native=true;host.invoke.mockReset();applyAccountSnapshot({revision:null,accounts:[]});migrationBlocked.value=false;run=undefined;view={profiles:{revision:'plans-a',imported:false,rows:[profile()]},active:false,paused:false,currentAccountIds:['saved-a'],manualTargets:{'original-plan':structuredClone(targets)},runs:[],error:null};host.invoke.mockImplementation(async(command:string)=>{
 if(command==='saved_accounts')return structuredClone(savedAccounts)
 if(command==='task_catalog')return[{key:'sign',name:'签到'},{key:'online',name:'在线奖励'},{key:'guildrace',name:'仅手动公会副本'},
  {key:'endless',name:'旧版无尽'},{key:'endless2',name:'无尽试炼'},{key:'heroexpedit',name:'旧版星际'},
  {key:'interstellar',name:'星际开拓'},{key:'labyrinth',name:'陨落迷宫'},{key:'reset_2day',name:'每2天重置'}]
 if(command==='workspace_settings')return{selected:['online']}
 if(command==='scheduler_snapshot')return structuredClone(view)
 if(command==='scheduler_run_once')return run
 if(command==='scheduler_remove'){view.profiles.rows=[];return structuredClone(view.profiles)}
 if(command==='scheduler_save'||command==='scheduler_enable'||command==='scheduler_import_legacy')return structuredClone(view.profiles)
 if(command==='scheduler_stop'||command==='scheduler_bind_current')return
 throw new Error(`Unexpected scheduler IPC ${command}`)
 })})
afterEach(()=>{app?.unmount();app=undefined;root?.remove();vi.useRealTimers()})
it('native reads never arm a plan or run game work, and browser preview sends no IPC',async()=>{
 host.native=false;mount();await settle();expect(host.invoke).not.toHaveBeenCalled();expect(root.textContent).toContain('原生客户端');app!.unmount();app=undefined;root.remove();host.native=true;mount();await settle();expect(host.invoke.mock.calls.some(call=>['scheduler_run_once','scheduler_save','scheduler_enable'].includes(call[0]))).toBe(false)
})
it('reflects a newly saved role binding and does not let a late mount read restore the old selector',async()=>{
 let finish!:(value:AccountStoreSnapshot)=>void
 host.invoke.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}))
 mount();await settle()
 const updated={revision:'accounts-b',accounts:[{...savedAccounts.accounts[0]!,primaryRole:{name:'Replacement',rid:8,serverId:'ns_301'}}]}
 applyAccountSnapshot(updated);await settle()
 const role=()=>[...root.querySelectorAll('select option[value="saved-a"]')].map(o=>o.textContent)
 expect(role()).toEqual(['Replacement · gjx'])
 expect(root.textContent).toContain('ns_300 · RID 7')
 finish(structuredClone(savedAccounts));await settle()
 expect(role()).toEqual(['Replacement · gjx'])
 expect(host.invoke.mock.calls.some(([name])=>name==='scheduler_bind_current'||name==='scheduler_run_once')).toBe(false)
})
it('can stop an existing batch while the account directory is unavailable and retries it on refresh',async()=>{
 let reject!:(cause:unknown)=>void
 host.invoke.mockImplementationOnce(()=>new Promise((_,no)=>{reject=no}))
 view.runs=[{scheduleId:'original-plan',batch:{runId:'original-run',active:true,stopping:false,rows:[]}}]
 mount();await settle();expect(button('停止本次').disabled).toBe(false)
 reject('账号库暂时无法读取');await settle()
 expect(root.textContent).toContain('账号库暂时无法读取')
 button('停止本次').click();await settle()
 expect(host.invoke.mock.calls.filter(([name])=>name==='scheduler_stop')).toEqual([['scheduler_stop',{id:'original-plan',runId:'original-run'}]])
 button('刷新').click();await settle()
 expect(root.textContent).not.toContain('账号库暂时无法读取')
 expect(root.textContent).toContain('运行目标：not-logged · Fixture · ns_300 · RID 7')
 expect(host.invoke.mock.calls.filter(([name])=>name==='saved_accounts')).toHaveLength(2)
})
it('uses the recorded trigger even when due and never infers the origin of a legacy dispatch',async()=>{
 const row=view.profiles.rows[0];mount();await settle();expect(root.textContent).not.toContain('上次触发')
 row.runCount=1;row.lastRun=1234;row.lastResult='completed';row.dispatchState='started'
 for(const [value,label] of [[undefined,'未记录'],['manual','手动运行'],['due','到点触发'],[null,'未记录']]){
  row.lastTrigger=value;button('刷新').click();await settle();expect(root.textContent).toContain(`上次触发：${label}`)
 }
 expect(host.invoke.mock.calls.some(c=>c[0]==='scheduler_run_once')).toBe(false)
})
it('unknown dispatch blocks edit/run but stop keeps the exact original owner',async()=>{
 view.profiles.rows[0].dispatchState='unknown';view.active=true;view.runs=[{scheduleId:'original-plan',batch:{runId:'original-batch',active:true,stopping:false,rows:[]}}];mount();await settle();expect(button('运行一次').disabled).toBe(true);expect(button('编辑').disabled).toBe(true);button('停止本次').click();await settle();expect(host.invoke.mock.calls.find(call=>call[0]==='scheduler_stop')).toEqual(['scheduler_stop',{id:'original-plan',runId:'original-batch'}]);expect(host.invoke.mock.calls.some(call=>call[0]==='scheduler_run_once')).toBe(false)
})
it('a restarted app shows the interrupted batch, without offering to edit, restart or remove it',async()=>{
 view.profiles.rows[0].dispatchState='started';view.profiles.rows[0].lastResult='running'
 mount();await settle()
 expect(root.textContent).toContain('上次运行中断，结果待核实')
 for(const label of ['运行一次','编辑','移除计划','停止本次'])expect(button(label).disabled).toBe(true)
 view.runs=[{scheduleId:'original-plan',batch:{runId:'original-batch',active:true,stopping:false,rows:[]}}]
 button('刷新').click();await settle()
 expect(root.textContent).not.toContain('上次运行中断');expect(root.textContent).toContain('运行中')
 expect(button('停止本次').disabled).toBe(false)
})
it('adopting current saved parameters saves current keys/IDs with disabled false and no transport or path inputs',async()=>{
 mount();await settle();button('新增计划').click();await settle();button('采用当前已保存任务和参数').click();await settle();const save=host.invoke.mock.calls.find(call=>call[0]==='scheduler_save');expect(save?.[1]).toMatchObject({input:{revision:'plans-a',profile:{id:null,enabled:false,accountIds:['saved-a'],tasks:['online'],intervalMin:120,catchUp:true}}});expect(JSON.stringify(save?.[1])).not.toMatch(/password|protocol|command|filePath|dataRoot/);expect(host.invoke.mock.calls.some(call=>call[0]==='scheduler_run_once')).toBe(false)
})
it('displays the native foreground target of an imported plan, without falling back to a saved batch account',async()=>{
 const row=view.profiles.rows[0];row.followsForeground=true;row.accountIds=[];row.legacyAccounts=['not-logged']
 delete view.manualTargets['original-plan']
 mount();await settle()
 expect(root.textContent).toContain('当前连接：等待符合计划的已连接角色')
 expect(button('运行一次').disabled).toBe(true)
 button('运行一次').click();await settle()
 expect(host.invoke.mock.calls.filter(([name])=>name==='scheduler_run_once')).toEqual([])
 view.manualTargets['original-plan']=targets
 button('刷新').click();await settle()
 expect(root.textContent).toContain('当前连接：not-logged · Fixture · ns_300 · RID 7')
 button('运行一次').click();await settle()
 expect(host.invoke.mock.calls.filter(([name])=>name==='scheduler_run_once')).toEqual([['scheduler_run_once',{id:'original-plan',revision:'plans-a',targets}]])
})
it('adopting saved tasks in an imported foreground plan retains its source despite a different batch selection',async()=>{
 const row=view.profiles.rows[0];row.followsForeground=true;row.accountIds=[];row.legacyAccounts=['not-logged']
 view.currentAccountIds=['other-account']
 mount();await settle();button('编辑').click();await settle()
 expect(root.querySelector('[data-modal]')?.textContent).toContain('not-logged')
 expect(root.querySelector('[data-modal]')?.textContent).not.toContain('改为跟随当前账号')
 host.invoke.mockImplementationOnce(async()=>({selected:['online','guildrace']}))
 button('采用当前已保存任务和参数').click();await settle()
 expect(host.invoke.mock.calls.filter(([name])=>name==='scheduler_save')).toEqual([['scheduler_save',{input:{
  revision:'plans-a',profile:{id:'original-plan',name:'Original plan',enabled:true,mode:'interval',time:'08:00',intervalMin:120,
   days:[0,1,2,3,4,5,6],tasks:['online'],accountIds:[],timezoneOffsetSeconds:28800,catchUp:true},useCurrentAccounts:false,
 }}]])
})
it('shows effective saved tasks even while a plan cannot be edited, without rewriting legacy keys',async()=>{
 const row=view.profiles.rows[0],original=['endless','endless2','heroexpedit','labyrinth','reset_2day']
 row.tasks=original;row.dispatchState='unknown'
 mount();await settle();expect(root.textContent).toContain('计划任务：无尽试炼、每2天重置');expect(button('编辑').disabled).toBe(true)
 row.dispatchState='';button('刷新').click();await settle();button('编辑').click();await settle()
 expect(selectedTasks()).toEqual(['endless2','reset_2day'])
 const name=root.querySelector<HTMLInputElement>('[data-modal] input:not([type])')!;name.value='只改名称';name.dispatchEvent(new Event('input'))
 button('保存计划').click();await settle();expect(savedTaskLists()).toEqual([original])
 row.tasks=[];button('刷新').click();await settle();expect(root.textContent).toContain('计划任务：跟随当前已保存选择')
})
it('only offers automatic canonical tasks and toggles exploration choices in both directions',async()=>{
 view.profiles.rows[0].tasks=['endless','reset_2day']
 mount();await settle();button('编辑').click();await settle()
 for(const key of ['endless','heroexpedit','guildrace'])expect(taskSelect().querySelector(`option[value="${key}"]`)).toBeNull()
 await chooseTasks('endless2','interstellar','reset_2day');expect(selectedTasks()).toEqual(['endless2','interstellar'])
 await chooseTasks('endless2','interstellar','labyrinth');expect(selectedTasks()).toEqual(['endless2','interstellar','labyrinth'])
 await chooseTasks('endless2','interstellar','labyrinth','reset_2day');expect(selectedTasks()).toEqual(['endless2','reset_2day'])
 button('保存计划').click();await settle();expect(savedTaskLists()).toEqual([['endless2','reset_2day']])
})
it.each(['draft','accounts'])('adoption cannot save its earlier selection after %s changes during the read',async change=>{
 mount();await settle();button('编辑').click();await settle()
 let finish!:(value:{selected:string[]})=>void
 host.invoke.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}))
 button('采用当前已保存任务和参数').click();await settle()
 if(change==='draft')await chooseTasks('online')
 else { view.currentAccountIds=['other-account'];button('刷新').click();await settle() }
 finish({selected:['sign']});await settle()
 expect(savedTaskLists()).toHaveLength(0)
 expect(root.querySelector('[data-modal]')?.textContent).toContain('请重新采用')
})
it('double manual clicks share one native request and a rejection is never automatically replayed',async()=>{
 let reject!:(cause:unknown)=>void;run=new Promise<void>((_,no)=>{reject=no});mount();await settle();button('运行一次').click();button('运行一次').click();await settle();expect(host.invoke.mock.calls.filter(call=>call[0]==='scheduler_run_once')).toEqual([['scheduler_run_once',{id:'original-plan',revision:'plans-a',targets}]]);reject('原角色已有待核实派发');await settle();expect(root.textContent).toContain('原角色已有待核实派发');button('刷新').click();await settle();expect(host.invoke.mock.calls.filter(call=>call[0]==='scheduler_run_once')).toHaveLength(1)
})
it('stale run and stop buttons cannot target replacement plans or batches with the same id',async()=>{
 mount();await settle()
 const oldRun=button('运行一次');view.profiles.revision='plans-b';button('刷新').click();await settle()
 oldRun.click();await settle();expect(host.invoke.mock.calls.some(c=>c[0]==='scheduler_run_once')).toBe(false)
 button('运行一次').click();await settle();expect(host.invoke.mock.calls.filter(c=>c[0]==='scheduler_run_once')).toEqual([['scheduler_run_once',{id:'original-plan',revision:'plans-b',targets}]])
 view.runs=[{scheduleId:'original-plan',batch:{runId:'first',active:true,stopping:false,rows:[]}}];button('刷新').click();await settle()
 const oldStop=button('停止本次');view.runs[0].batch.runId='replacement';button('刷新').click();await settle()
 oldStop.click();await settle();expect(host.invoke.mock.calls.some(c=>c[0]==='scheduler_stop')).toBe(false)
 button('停止本次').click();await settle();expect(host.invoke.mock.calls.filter(c=>c[0]==='scheduler_stop')).toEqual([['scheduler_stop',{id:'original-plan',runId:'replacement'}]])
 view.runs[0].batch.runId=null;button('刷新').click();await settle();expect(button('停止本次').disabled).toBe(true)
})
it('a rebound account with an unchanged plan requires the newly displayed target, never a retained receipt or stale click',async()=>{
 mount();await settle();expect(root.textContent).toContain('运行目标：not-logged · Fixture · ns_300 · RID 7')
 const before=button('运行一次');const next=[{accountId:'saved-a',rid:99,serverId:'ns_301'}]
 view.manualTargets['original-plan']=next;button('刷新').click();await settle()
 expect(root.textContent).toContain('运行目标：not-logged · ns_301 · RID 99');before.click();expect(host.invoke.mock.calls.some(c=>c[0]==='scheduler_run_once')).toBe(false)
 button('运行一次').click();await settle();expect(host.invoke.mock.calls.filter(c=>c[0]==='scheduler_run_once')).toEqual([['scheduler_run_once',{id:'original-plan',revision:'plans-a',targets:next}]])
 view.profiles.rows[0].targets=targets;view.manualTargets={};button('刷新').click();await settle()
 expect(root.textContent).toContain('未确认账号与角色');expect(button('运行一次').disabled).toBe(true)
})
it('a failed poll disables mutations and preserves the open draft until a fresh read',async()=>{
 vi.useFakeTimers();mount();await settle();button('编辑').click();await settle()
 const name=root.querySelector<HTMLInputElement>('[data-modal] input:not([type])')!
 name.value='未保存草稿';name.dispatchEvent(new Event('input'));await settle()
 host.invoke.mockRejectedValueOnce('定时快照读取失败');await vi.advanceTimersByTimeAsync(2000);await settle()
 expect(root.textContent).toContain('定时快照读取失败')
 for(const label of ['运行一次','停止本次','编辑','移除计划','新增计划','导入原定时计划','采用此选择','保存计划','采用当前已保存任务和参数']){
  expect(button(label).disabled).toBe(true);button(label).click()
 }
 expect(host.invoke.mock.calls.some(c=>['scheduler_run_once','scheduler_stop','scheduler_save','scheduler_enable','scheduler_remove','scheduler_bind_current','scheduler_import_legacy'].includes(c[0]))).toBe(false)
 expect(name.value).toBe('未保存草稿');await vi.advanceTimersByTimeAsync(2000);await settle()
 expect(root.textContent).not.toContain('定时快照读取失败');expect(button('保存计划').disabled).toBe(false);expect(name.value).toBe('未保存草稿')
 button('保存计划').click();await settle()
 expect(host.invoke.mock.calls.filter(c=>c[0]==='scheduler_save').map(c=>c[1].input.profile.name)).toEqual(['未保存草稿'])
})
it.each(['migration','scheduler'])('preserves an open draft and stops only the original batch during %s pause',async source=>{
 mount();await settle();button('编辑').click();await settle()
 const input=root.querySelector<HTMLInputElement>('[data-modal] input:not([type])')!
 input.value='等待恢复的计划';input.dispatchEvent(new Event('input'));await settle()
 view.runs=[{scheduleId:'original-plan',batch:{runId:'original-run',active:true,stopping:false,rows:[]}}]
 if(source==='migration')migrationBlocked.value=true
 else view.paused=true
 button('刷新').click();await settle()
 expect(root.textContent).toContain('当前不可修改或启动定时计划')
 for(const action of ['保存计划','采用当前已保存任务和参数','运行一次','新增计划','编辑','导入原定时计划','采用此选择','移除计划']){
  expect(button(action).disabled).toBe(true);button(action).click()
 }
 const toggle=root.querySelector<HTMLInputElement>('input[type="checkbox"]')!
 expect(toggle.disabled).toBe(true)
 toggle.dispatchEvent(new Event('change'));await settle()
 expect(input.value).toBe('等待恢复的计划')
 expect(host.invoke.mock.calls.filter(([name])=>/^scheduler_(save|enable|run_once|bind_current|import_legacy|remove)$/.test(name))).toEqual([])
 expect(button('停止本次').disabled).toBe(false);button('停止本次').click();await settle()
 expect(host.invoke.mock.calls.filter(([name])=>name==='scheduler_stop')).toEqual([['scheduler_stop',{id:'original-plan',runId:'original-run'}]])
 migrationBlocked.value=false;view.paused=false;view.runs=[]
 button('刷新').click();await settle()
 expect(input.value).toBe('等待恢复的计划')
 button('保存计划').click();await settle()
 expect(host.invoke.mock.calls.filter(([name])=>name==='scheduler_save')[0]?.[1]).toMatchObject({input:{revision:'plans-a',profile:{name:'等待恢复的计划'}}})
})
it('a previously stoppable batch loses its stop control while polling is unconfirmed',async()=>{
 vi.useFakeTimers();view.runs=[{scheduleId:'original-plan',batch:{runId:'known-run',active:true,stopping:false,rows:[]}}]
 mount();await settle();const old=button('停止本次');expect(old.disabled).toBe(false)
 host.invoke.mockRejectedValueOnce('本次读取失败');await vi.advanceTimersByTimeAsync(2000);await settle()
 expect(old.disabled).toBe(true);old.click();await settle();expect(host.invoke.mock.calls.some(c=>c[0]==='scheduler_stop')).toBe(false)
 view.runs[0].batch.runId='new-run';await vi.advanceTimersByTimeAsync(2000);await settle()
 expect(button('停止本次').disabled).toBe(false);old.click();await settle();expect(host.invoke.mock.calls.some(c=>c[0]==='scheduler_stop')).toBe(false)
})
it('a pending accepted batch stays fenced even after disabling it, unlike known terminal outcomes',async()=>{
 const p=view.profiles.rows[0];p.lastResult='pending';p.dispatchState='started';p.enabled=false
 mount();await settle();expect(root.textContent).toContain('上次执行结果待核实')
 for(const label of ['运行一次','编辑','移除计划'])expect(button(label).disabled).toBe(true)
 expect(root.querySelector<HTMLInputElement>('input[type="checkbox"]')!.disabled).toBe(true)
 for(const [last,label] of [['completed','已完成'],['failed','失败'],['cancelled','已取消']]){
  p.lastResult=last;button('刷新').click();await settle()
  expect(root.textContent).toContain(`上次：${label}`);expect(root.textContent).not.toContain('待核实')
  for(const action of ['运行一次','编辑','移除计划'])expect(button(action).disabled).toBe(false)
 }
})
it('a refreshed version cannot let an old open draft overwrite a different saved role or schedule',async()=>{
 mount();await settle();button('编辑').click();await settle()
 const name=root.querySelector<HTMLInputElement>('[data-modal] input:not([type])')!
 name.value='我的草稿';name.dispatchEvent(new Event('input'));await settle()
 view.profiles.revision='plans-b';view.profiles.rows[0].accountIds=['other-account']
 button('刷新').click();await settle();button('保存计划').click();await settle()
 expect(host.invoke.mock.calls.filter(call=>call[0]==='scheduler_save')).toHaveLength(0)
 expect(root.querySelector('[data-modal]')?.textContent).toContain('草稿未保存')
 expect(name.value).toBe('我的草稿')
 button('取消').click();await settle();button('编辑').click();await settle();button('保存计划').click();await settle()
 expect(host.invoke.mock.calls.find(call=>call[0]==='scheduler_save')?.[1]).toMatchObject({input:{revision:'plans-b',profile:{accountIds:['other-account']}}})
})
it('an adoption reply after cancel cannot save a reopened plan',async()=>{
 mount();await settle();button('编辑').click();await settle()
 let finish!:(value:{selected:string[]})=>void
 host.invoke.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}))
 button('采用当前已保存任务和参数').click();await settle();button('取消').click();await settle()
 button('新增计划').click();await settle();finish({selected:['online']});await settle()
 expect(host.invoke.mock.calls.filter(call=>call[0]==='scheduler_save')).toHaveLength(0)
 expect(root.querySelector('[data-modal]')).not.toBeNull()
})
it('removal needs explicit confirmation of the same plan revision and never invokes gameplay',async()=>{
 mount();await settle();button('移除计划').click();await settle();button('保留计划').click();await settle()
 expect(host.invoke.mock.calls.filter(c=>c[0]==='scheduler_remove')).toHaveLength(0)
 button('移除计划').click();await settle();view.profiles.revision='plans-b';button('刷新').click();await settle()
 button('确认移除').click();await settle();expect(host.invoke.mock.calls.filter(c=>c[0]==='scheduler_remove')).toHaveLength(0)
 button('移除计划').click();await settle();button('确认移除').click();await settle()
 expect(host.invoke.mock.calls.filter(c=>c[0]==='scheduler_remove')).toEqual([['scheduler_remove',{revision:'plans-b',id:'original-plan'}]])
 expect(root.textContent).not.toContain('移除计划');expect(host.invoke.mock.calls.some(c=>c[0]==='scheduler_run_once')).toBe(false)
})
it.each(['unknown','reserved','running','pending'])('cannot remove a plan with outstanding %s work',async state=>{
 view.profiles.rows[0].dispatchState=['running','pending'].includes(state)?'started':state
 view.profiles.rows[0].lastResult=state;mount();await settle();expect(button('移除计划').disabled).toBe(true)
})
it('keeps legacy account selection on rename and only clears it on explicit opt-in',async()=>{
 view.profiles.rows[0].accountIds=[];view.profiles.rows[0].legacyAccounts=['old-login']
 mount();await settle();button('编辑').click();await settle()
 expect(root.querySelector('[data-modal]')?.textContent).toContain('old-login')
 button('保存计划').click();await settle();button('编辑').click();await settle()
 const opt=[...root.querySelectorAll('label')].find(row=>row.textContent?.includes('改为跟随当前账号'))!
 opt.querySelector('input')!.click();await settle();button('保存计划').click();await settle()
 expect(host.invoke.mock.calls.filter(c=>c[0]==='scheduler_save').map(c=>c[1].input.useCurrentAccounts)).toEqual([false,true])
})
const settledRole=(rid=7)=>({accountId:'saved-a',rid,serverId:'ns_300',status:'pending',historyId:`history-${rid}`,resourcesQueried:2})
function historyRecord(rid=7):ExecutionRecord{return{id:`history-${rid}`,at:'2026-11-18T01:02:03Z',role:{rid,serverId:'ns_300',name:`Original ${rid}`,level:100},generation:1,
 results:[{task:'sign',kind:'completed',done:1,detail:`原确认 ${rid}`}],remaining:['online'],stopReason:'原任务中止',resourcesQueried:2}}
const showRecord=(rid=7)=>root.querySelector<HTMLButtonElement>(`button[aria-label="查看 ns_300 ${rid} 执行记录"]`)!
it('explicitly reopens a settled role record by exact id and shows the original outcomes',async()=>{
 view.profiles.rows[0].lastRuns=[settledRole(),{...settledRole(8),historyId:null,status:'failed'}]
 mount();await settle();expect(root.textContent).toContain('Fixture · ns_300 · RID 7');expect(root.textContent).toContain('history-7')
 expect(root.textContent).toContain('ns_300 · RID 8');expect(root.textContent).toContain('无执行编号');expect(showRecord(8)).toBeNull()
 expect(host.invoke.mock.calls.some(c=>c[0]==='execution_history_record')).toBe(false)
 host.invoke.mockResolvedValueOnce(historyRecord());showRecord().click();await settle()
 const detail=root.querySelector('[aria-label="定时执行记录"]')!
 for(const text of ['Original 7','原确认 7','已确认 1 项','原任务中止','未执行：在线奖励','资源查询 2 项','history-7'])expect(detail.textContent).toContain(text)
 expect(host.invoke.mock.calls.filter(c=>c[0]==='execution_history_record')).toEqual([['execution_history_record',{id:'history-7'}]])
 expect(host.invoke.mock.calls.some(c=>c[0]==='scheduler_run_once')).toBe(false)
 button('收起记录').click();await settle();expect(root.querySelector('[aria-label="定时执行记录"]')).toBeNull()
})
it('reads stored steps and distinguishes unresolved writes from pending local finalization',async()=>{
 view.profiles.rows[0].lastRuns=[settledRole()]
 view.paused=true
 const record:ExecutionRecord={...historyRecord(),stepSource:'selectedTasks',
  verification:[{task:'sign',writeResultUnknown:true,mirrorFinalizationPending:false},
   {task:'giftcode',writeResultUnknown:false,mirrorFinalizationPending:true}],
  steps:[{task:'sign',phase:'started',detail:'原批次启动'}, {task:'sign',phase:'pending',detail:'原回包待核实，未重发'}]}
 mount();await settle()
 host.invoke.mockResolvedValueOnce(record);showRecord().click();await settle()
 const detail=root.querySelector('[aria-label="定时执行记录"]')!
 expect(detail.textContent).toContain('签到：原操作结果待核实')
 expect(detail.textContent).toContain('giftcode：本地记录待核实')
 expect(detail.textContent).not.toContain('签到：本地记录待核实')
 const steps=detail.querySelector('details')!
 expect(steps.querySelector('summary')?.textContent).toBe('执行步骤（2）')
 expect([...steps.querySelectorAll('li p')].map(row=>row.textContent)).toEqual(['原批次启动','原回包待核实，未重发'])
 expect(host.invoke.mock.calls.filter(([name])=>name.startsWith('execution_history'))).toEqual([['execution_history_record',{id:'history-7'}]])
 expect(host.invoke.mock.calls.some(([name])=>name==='scheduler_run_once'||name==='scheduler_save')).toBe(false)
})
it.each(['missing','id','rid','server'])('does not render absent or foreign schedule history: %s',async(which)=>{
 view.profiles.rows[0].lastRuns=[settledRole()];mount();await settle()
 const record=historyRecord();if(which==='id')record.id='changed';if(which==='rid')record.role.rid=8;if(which==='server')record.role.serverId='ns_301'
 host.invoke.mockResolvedValueOnce(which==='missing'?null:record);showRecord().click();await settle()
 expect(root.querySelector('[role="alert"]')?.textContent).toContain(which==='missing'?'未找到':'不符');expect(root.textContent).not.toContain('原确认 7')
})
it.each(['other selection','plan','batch','reopened','closed'])('a late execution record cannot cross its original scheduler scope: %s',async(change)=>{
 view.profiles.rows[0].lastRuns=[settledRole(),settledRole(8)];mount();await settle()
 let finish!:(value:unknown)=>void;host.invoke.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}));showRecord().click();await settle()
 if(change==='other selection'){
  host.invoke.mockResolvedValueOnce(historyRecord(8));showRecord(8).click();await settle()
 }else if(change==='plan'||change==='batch'){
  if(change==='plan')view.profiles.revision='replacement'
  else view.runs=[{scheduleId:'original-plan',batch:{runId:'new-batch',active:true,stopping:false,rows:[]}}]
  button('刷新').click();await settle()
 }else if(change==='reopened'){
  app!.unmount();app=undefined;root.remove();mount();await settle()
 }else{button('收起记录').click();await settle()}
 finish(historyRecord());await settle();expect(root.textContent).not.toContain('原确认 7')
 if(change==='other selection')expect(root.textContent).toContain('原确认 8')
 else expect(root.querySelector('[aria-label="定时执行记录"]')).toBeNull()
})
