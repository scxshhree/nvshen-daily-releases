import { afterEach,beforeEach,describe,expect,it,vi } from 'vitest'
import { createApp,defineComponent,h,nextTick,ref,type App,type Ref } from 'vue'
import FormationEditor from './components/FormationEditor.vue'
import { loadSettings } from './settings'
import type { FormationEditor as Editor } from './formation-types'
const uuid=/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/
const host=vi.hoisted(()=>({invoke:vi.fn(),native:true}))
const shared=vi.hoisted(()=>({settings:null as Ref<{revision:string|null}>|null,loaded:null as Ref<boolean>|null,busy:null as Ref<boolean>|null}))
vi.mock('@tauri-apps/api/core',()=>({invoke:host.invoke,isTauri:()=>host.native}))
vi.mock('./settings',()=>({settingsState:new Proxy({},{get:(_,key)=>shared.settings?.[key as 'value']}),settingsLoaded:new Proxy({},{get:(_,key)=>shared.loaded?.[key as 'value']}),settingsBusy:{get value(){return shared.busy?.value??false},set value(value:boolean){shared.busy!.value=value}},loadSettings:vi.fn(),cloneSettings:<T,>(value:T):T=>JSON.parse(JSON.stringify(value))}))
vi.mock('naive-ui',()=>({
 NButton:defineComponent({props:['disabled'],setup:(p,{slots})=>()=>h('button',{disabled:p.disabled},slots.default?.())}),
 NInputNumber:defineComponent({props:['value','disabled'],emits:['update:value'],setup:(p,{attrs,emit})=>()=>h('input',{...attrs,type:'number',disabled:p.disabled,value:p.value,onInput:(e:Event)=>emit('update:value',Number((e.target as HTMLInputElement).value))})}),
 NSelect:defineComponent({props:['value','disabled','options','clearable'],emits:['update:value'],setup:(p,{attrs,emit})=>()=>h('select',{...attrs,disabled:p.disabled,value:p.value,onChange:(e:Event)=>{const v=(e.target as HTMLSelectElement).value;const choice=p.options.find((o:{value:string|number})=>String(o.value)===v);emit('update:value',choice?.value??null)}},[p.clearable?h('option',{value:''},'空'):null,...p.options.map((o:{value:string|number;label:string;disabled?:boolean})=>h('option',{value:o.value,disabled:o.disabled},o.label))])}),
}))
let app:App|undefined,root:HTMLDivElement,data:Editor
const session={generation:7,connected:true,selected:{rid:7,serverId:'ns_300',name:'Fixture'},phase:'idle'}
async function settle(){for(let i=0;i<8;i++){await Promise.resolve();await nextTick()}}
function button(label:string){const b=[...root.querySelectorAll('button')].find(b=>b.textContent?.trim()===label);expect(b).toBeDefined();return b!}
function mount(blocked?:ReturnType<typeof ref<boolean>>){root=document.createElement('div');document.body.append(root);app=createApp(defineComponent({setup:()=>()=>h(FormationEditor,{session:session as never,blocked:blocked?.value})}));app.mount(root)}
async function select(label:string,value:string){const s=root.querySelector<HTMLSelectElement>(`[aria-label="${label}"]`)!;s.value=value;s.dispatchEvent(new Event('change',{bubbles:true}));await settle()}
beforeEach(()=>{host.native=true;host.invoke.mockReset();vi.mocked(loadSettings).mockReset();shared.settings=ref({revision:'saved-1'});shared.loaded=ref(true);shared.busy=ref(false)
 data={generation:7,revision:'saved-1',role:{rid:7,serverId:'ns_300',name:'Fixture'},state:{mode:'arena',teams:[{order:1,formation:1,hallows:0,positions:[{pos:1,id:1}]}],party:[],round:0,combat:0},heroes:[{id:1,flag:0,bid:1001,level:80,star:5,power:100,name:'原伙伴'},{id:2,flag:0,bid:1002,level:80,star:5,power:90,name:'新伙伴'}],hallows:[],forms:[{id:1,name:'尖峰',level:1,positions:[1,2,3,4,5]}],level:80,receipts:[]}
 host.invoke.mockImplementation(async(command:string,args?:Record<string,unknown>)=>{if(command==='formation_global_plan')return{revision:'saved-1',plan:0};if(command==='formation_query')return JSON.parse(JSON.stringify(data));if(command==='formation_preview'){const r=args!.request as {base:Editor['state'];target:Editor['state']['teams']};return{...r.base,teams:r.target}}if(command==='formation_apply')return{state:data.state,changed:true,receipt:'confirmed-native',detail:'已独立查询确认阵容保存'};if(command==='stop_foreground_request')return true;if(command==='formation_save_global_plan')return{revision:'saved-2',plan:args!.plan};throw new Error(command)})
})
afterEach(()=>{app?.unmount();app=undefined;root?.remove()})
describe('normal functional formation editor',()=>{
 it('allows local plan reads while blocked and requires the current settings version before saving',async()=>{
  const blocked=ref(true)
  mount(blocked);await settle()
  expect(button('读取全局方案').disabled).toBe(false)
  expect(button('保存全局方案').disabled).toBe(true)
  blocked.value=false;await settle()
  expect(button('保存全局方案').disabled).toBe(false)
  shared.settings!.value.revision='newer-settings';await settle()
  expect(button('保存全局方案').disabled).toBe(true)
  button('保存全局方案').click()
  expect(host.invoke.mock.calls.some(([name])=>name==='formation_save_global_plan')).toBe(false)
  host.invoke.mockResolvedValueOnce({revision:'newer-settings',plan:4})
  button('读取全局方案').click();await settle()
  expect(button('保存全局方案').disabled).toBe(false)
  expect(root.querySelector<HTMLInputElement>('[aria-label="全局阵容方案"]')!.value).toBe('4')
 })
 it('refreshes shared settings after a confirmed global plan save even when navigating away',async()=>{
  let resolve!:(value:unknown)=>void
  mount();await settle()
  host.invoke.mockImplementationOnce(()=>new Promise(r=>resolve=r))
  vi.mocked(loadSettings).mockImplementationOnce(async()=>{shared.settings!.value.revision='committed-settings'})
  button('保存全局方案').click();await settle()
  expect(shared.busy!.value).toBe(true)
  app!.unmount();app=undefined
  resolve({revision:'committed-settings',plan:0});await settle()
  expect(loadSettings).toHaveBeenCalledTimes(1)
  expect(shared.settings!.value.revision).toBe('committed-settings')
  expect(shared.busy!.value).toBe(false)
  expect(host.invoke.mock.calls.filter(([name])=>name==='formation_save_global_plan')).toHaveLength(1)
 })
 it('does not apply an old global plan save reply after a newer settings read',async()=>{
  let resolve!:(value:unknown)=>void
  mount();await settle()
  const plan=root.querySelector<HTMLInputElement>('[aria-label="全局阵容方案"]')!
  plan.value='7';plan.dispatchEvent(new Event('input',{bubbles:true}));await settle()
  host.invoke.mockImplementationOnce(()=>new Promise(r=>resolve=r))
  button('保存全局方案').click();await settle()
  shared.settings!.value.revision='unrelated-newer-settings';await settle()
  resolve({revision:'previous-settings',plan:7});await settle()
  expect(loadSettings).not.toHaveBeenCalled()
  expect(shared.settings!.value.revision).toBe('unrelated-newer-settings')
  expect(button('保存全局方案').disabled).toBe(true)
  expect(root.textContent).not.toContain('全局阵容方案已保存')
 })
 it('refreshes only ship choices, keeping all team edits and invalidating the prior confirmation',async()=>{
  data.hallows=[{id:1,step:3,name:'旧星舰'}]
  mount();await settle();button('查询当前阵容').click();await settle()
  await select('星舰','1');await select('阵位1','0:2')
  button('核对并预览').click();await settle()
  expect(root.querySelector('[aria-label="确认修改游戏阵容"]')).not.toBeNull()
  host.invoke.mockImplementationOnce(async (command,args)=>{
   expect(command).toBe('formation_query_hallows')
   return{input:args.input,hallows:[{id:2,step:7,name:'新星舰'}]}
  })
  button('刷新星舰').click();await settle()
  const ships=root.querySelector<HTMLSelectElement>('[aria-label="星舰"]')!
  expect(ships.value).toBe('1')
  expect(ships.selectedOptions[0]?.disabled).toBe(true)
  expect([...ships.options].some(option=>option.textContent==='新星舰（阶7）')).toBe(true)
  expect(root.querySelector<HTMLSelectElement>('[aria-label="阵位1"]')?.value).toBe('0:2')
  expect(root.querySelector('[aria-label="确认修改游戏阵容"]')).toBeNull()
  expect(host.invoke.mock.calls.filter(([name])=>name==='formation_query')).toHaveLength(1)
  expect(host.invoke.mock.calls.some(([name])=>name==='formation_apply')).toBe(false)
 })
 it('drops a ship-list reply after switching the settings revision',async()=>{
  let finish!:(value:unknown)=>void
  mount();await settle();button('查询当前阵容').click();await settle()
  host.invoke.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve}))
  button('刷新星舰').click();await settle()
  shared.settings!.value!.revision='new-saved';await settle()
  finish({input:{generation:7,rid:7,serverId:'ns_300',revision:'saved-1',mode:'arena'},hallows:[{id:2,step:7,name:'过期星舰'}]})
  await settle()
  expect(root.textContent).not.toContain('过期星舰')
  expect(root.querySelector('[aria-label="星舰"]')).toBeNull()
 })
 it('copies only the active draft team in the old JSON format without saving it',async()=>{
  data.state.teams.push({order:2,formation:1,hallows:0,positions:[{pos:3,id:2}]})
  mount();await settle();button('查询当前阵容').click();await settle()
  expect(host.invoke.mock.calls.map(([name])=>name)).toEqual(['formation_global_plan','formation_query'])
  host.invoke.mockResolvedValueOnce(undefined).mockResolvedValueOnce(undefined)
  await select('阵位1','0:2');button('复制 JSON').click();await settle()
  button('第2队').click();await settle();button('复制 JSON').click();await settle()
  expect(host.invoke.mock.calls.slice(2)).toEqual([
   ['application_write_clipboard',{text:'[{"pos":"1","id":"2"}]'}],
   ['application_write_clipboard',{text:'[{"pos":"3","id":"2"}]'}],
  ])
  expect(root.textContent).toContain('已复制当前队草稿 JSON')
 })
 it('clears only the active draft positions and invalidates the old save confirmation',async()=>{
  data.state.teams.push({order:2,formation:1,hallows:0,positions:[{pos:3,id:2}]})
  mount();await settle();button('查询当前阵容').click();await settle()
  button('核对并预览').click();await settle()
  const approval=root.querySelector<HTMLInputElement>('[aria-label="确认修改游戏阵容"]')!
  approval.checked=true;approval.dispatchEvent(new Event('change',{bubbles:true}));await settle()
  button('清空草稿').click();await settle()
  expect(root.querySelector('[aria-label="确认修改游戏阵容"]')).toBeNull()
  expect(button('清空草稿').disabled).toBe(true)
  expect(root.textContent).toContain('游戏阵容未改动')
  button('核对并预览').click();await settle()
  expect(host.invoke.mock.calls.filter(([name])=>name==='formation_preview').at(-1)?.[1]?.request).toMatchObject({
   base:data.state,target:[{...data.state.teams[0],positions:[]},data.state.teams[1]],
  })
  expect(host.invoke.mock.calls.some(([name])=>name==='formation_apply')).toBe(false)
 })
 it('shrinks a six-partner team before native preview and apply without modifying the other team or the queried base',async()=>{
  data.state.mode='heavenboss'
  data.forms.push({id:11,name:'破鋒陣',level:1,positions:[1,2,3,4,5,6]})
  data.state.teams[0]={order:1,formation:11,hallows:0,positions:[1,2,3,4,5,6].map(pos=>({pos,id:pos}))}
  data.state.teams.push({order:2,formation:11,hallows:0,positions:[{pos:6,id:7}]})
  mount();await settle();await select('布阵玩法','heavenboss');button('查询当前阵容').click();await settle()
  button('核对并预览').click();await settle()
  const initialAck=root.querySelector<HTMLInputElement>('[aria-label="确认修改游戏阵容"]')!
  initialAck.checked=true;initialAck.dispatchEvent(new Event('change',{bubbles:true}));await settle()
  await select('阵法','1')
  expect(root.querySelector('[aria-label="阵位6"]')).toBeNull()
  expect(root.querySelector('[aria-label="确认修改游戏阵容"]')).toBeNull()
  expect(host.invoke.mock.calls.some(c=>c[0]==='formation_apply')).toBe(false)
  button('核对并预览').click();await settle()
  const target=[{...data.state.teams[0],formation:1,positions:[1,2,3,4,5].map(pos=>({pos,id:pos}))},data.state.teams[1]]
  const request=host.invoke.mock.calls.filter(c=>c[0]==='formation_preview').at(-1)![1]!.request
  expect(request).toMatchObject({base:data.state,target})
  expect(button('明确保存到游戏').disabled).toBe(true)
  const ack=root.querySelector<HTMLInputElement>('[aria-label="确认修改游戏阵容"]')!
  ack.checked=true;ack.dispatchEvent(new Event('change',{bubbles:true}));await settle();button('明确保存到游戏').click();await settle()
  expect(host.invoke.mock.calls.filter(c=>c[0]==='formation_apply')).toEqual([['formation_apply',{requestId:expect.stringMatching(uuid),request}]])
 })
 it('only the active save can be stopped, its original receipt still publishes once',async()=>{
  mount();await settle();button('查询当前阵容').click();await settle();await select('阵位1','0:2');button('核对并预览').click();await settle()
  const ack=root.querySelector<HTMLInputElement>('[aria-label="确认修改游戏阵容"]')!
  ack.checked=true;ack.dispatchEvent(new Event('change',{bubbles:true}));await settle()
  let resolve!:(value:unknown)=>void;const result=new Promise(r=>resolve=r)
  host.invoke.mockImplementation(async(command:string)=>command==='formation_apply'?result:command==='stop_foreground_request')
  button('明确保存到游戏').click();await settle();const stop=button('停止本次布阵操作');stop.click();stop.click();await settle()
  const issued=host.invoke.mock.calls.filter(c=>['formation_query','formation_preview','formation_apply'].includes(c[0])).map(c=>c[1].requestId)
  expect(issued.every(id=>uuid.test(id))).toBe(true);expect(new Set(issued).size).toBe(3)
  expect(host.invoke.mock.calls.filter(c=>c[0]==='stop_foreground_request')).toEqual([['stop_foreground_request',{requestId:issued[2]}]])
  resolve({state:data.state,changed:true,receipt:'original',detail:'原请求保存已确认'});await settle()
  expect(root.textContent).toContain('原请求保存已确认');expect(host.invoke.mock.calls.filter(c=>c[0]==='formation_apply')).toHaveLength(1)
 })
 it('applying the global form compacts sparse slots in original order and preserves the rented partner flag',async()=>{
  data.state.mode='planes'
  data.forms.push({id:11,name:'破鋒陣',level:1,positions:[1,2,3,4,5,6]})
  data.state.teams[0]={order:1,formation:11,hallows:0,positions:[{pos:6,id:2,flag:1},{pos:2,id:1,flag:0}]}
  mount();await settle();await select('布阵玩法','planes');button('查询当前阵容').click();await settle()
  const plan=root.querySelector<HTMLInputElement>('[aria-label="全局阵容方案"]')!
  plan.value='1';plan.dispatchEvent(new Event('input',{bubbles:true}));await settle()
  button('使用全局方案到草稿').click();await settle();button('核对并预览').click();await settle()
  expect(host.invoke.mock.calls.find(c=>c[0]==='formation_preview')?.[1]).toMatchObject({request:{
   base:data.state,target:[{order:1,formation:1,hallows:0,positions:[{pos:1,id:1,flag:0},{pos:2,id:2,flag:1}]}]}})
  expect(host.invoke.mock.calls.some(c=>c[0]==='formation_apply')).toBe(false)
 })
 it('queries and edits locally, requires a fresh native preview and explicit confirmation before one typed apply',async()=>{mount();await settle();await button('查询当前阵容').click();await settle();await select('阵位1','0:2');expect(host.invoke.mock.calls.some(c=>c[0]==='formation_apply')).toBe(false);expect(root.textContent).toContain('游戏当前阵容');expect(root.textContent).toContain('编辑草稿');button('核对并预览').click();await settle();expect(button('明确保存到游戏').disabled).toBe(true);const ack=root.querySelector<HTMLInputElement>('[aria-label="确认修改游戏阵容"]')!;ack.checked=true;ack.dispatchEvent(new Event('change',{bubbles:true}));await settle();button('明确保存到游戏').click();button('明确保存到游戏').click();await settle();const calls=host.invoke.mock.calls.filter(c=>c[0]==='formation_apply');expect(calls).toHaveLength(1);expect(calls[0]![1]).toEqual({requestId:expect.stringMatching(uuid),request:{input:{generation:7,rid:7,serverId:'ns_300',revision:'saved-1',mode:'arena'},base:data.state,target:[{order:1,formation:1,hallows:0,positions:[{pos:1,id:2}]}]}});expect(root.textContent).toContain('已独立查询确认阵容保存')})
 it('a retained unknown native receipt disables preview/apply without clearing or replaying it',async()=>{data.receipts=[{id:'pending-original',mode:'arena',state:'attempted',before:data.state,target:data.state,created:1}];mount();await settle();button('查询当前阵容').click();await settle();expect(button('核对并预览').disabled).toBe(true);expect(root.textContent).toContain('pending-original');expect(root.textContent).toContain('未确认的布阵请求');expect(host.invoke.mock.calls.some(c=>c[0]==='formation_apply'||c[0]==='formation_preview')).toBe(false)})
 it('labyrinth query is displayed with its original adventure-start semantics and sends no ordinary save',async()=>{data.state={mode:'labyrinth',teams:[],party:[{id:77,bid:1001,hp:65}],round:77,combat:3};mount();await settle();await select('布阵玩法','labyrinth');button('查询当前阵容').click();await settle();expect(root.textContent).toContain('设置迷宫队伍会开启冒险');expect(root.textContent).toContain('当前生命65');expect([...root.querySelectorAll('button')].some(b=>b.textContent==='核对并预览')).toBe(false);expect((host.invoke.mock.calls.filter(c=>c[0]==='formation_query')[0]![1]!.input as {mode:string}).mode).toBe('labyrinth')})
 it('an unfinished query after settings revision changes cannot publish a stale editable plan',async()=>{let resolve!:(v:Editor)=>void;const waiting=new Promise<Editor>(r=>resolve=r);host.invoke.mockImplementation(async(command:string)=>command==='formation_query'?waiting:{revision:'saved-1',plan:0});mount();await settle();button('查询当前阵容').click();await settle();shared.settings!.value!.revision='new-saved';await settle();resolve(data);await settle();expect(root.textContent).not.toContain('当前角色：Fixture');expect(host.invoke.mock.calls.some(c=>c[0]==='formation_apply')).toBe(false)})
 it('browser preview never queries or changes native accounts or formations',async()=>{host.native=false;mount();await settle();expect(host.invoke).not.toHaveBeenCalled();expect(button('查询当前阵容').disabled).toBe(true)})
})
