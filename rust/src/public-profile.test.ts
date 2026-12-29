import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest'
import {createApp,defineComponent,h,nextTick,ref,type App} from 'vue'
import PublicProfile from './components/PublicProfile.vue'
import type {PublicProfile as Profile,PublicSearch} from './public-profile-types'
const uuid=/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/
const host=vi.hoisted(()=>({native:true,invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({invoke:host.invoke,isTauri:()=>host.native}))
vi.mock('naive-ui',()=>({NButton:defineComponent({props:['disabled'],setup:(p,{slots})=>()=>h('button',{disabled:p.disabled},slots.default?.())}),NInput:defineComponent({props:['value','disabled'],emits:['update:value'],setup:(p,{attrs,emit})=>()=>h('input',{...attrs,disabled:p.disabled,value:p.value,onInput:(e:Event)=>emit('update:value',(e.target as HTMLInputElement).value)})}),NCheckbox:defineComponent({props:['checked','disabled'],emits:['update:checked'],setup:(p,{emit,slots})=>()=>h('label',[h('input',{type:'checkbox',checked:p.checked,disabled:p.disabled,onChange:(e:Event)=>emit('update:checked',(e.target as HTMLInputElement).checked)}),slots.default?.()])}),NSelect:defineComponent({props:['value','disabled','options'],emits:['update:value'],setup:(p,{attrs,emit})=>()=>h('select',{...attrs,disabled:p.disabled,value:p.value,onChange:(e:Event)=>{const v=(e.target as HTMLSelectElement).value;emit('update:value',p.options.find((o:{value:string|number})=>String(o.value)===v)?.value)}},p.options.map((o:{value:string|number;label:string})=>h('option',{value:o.value},o.label)))})}))
let app:App|undefined,root:HTMLDivElement,result:Profile,search:PublicSearch
const current={generation:7,rid:7,serverId:'ns_300'}
const session=ref({generation:7,connected:true,selected:{rid:7,serverId:'ns_300',name:'Fixture'},phase:'idle'})
async function settle(){for(let i=0;i<8;i++){await Promise.resolve();await nextTick()}}
function mount(){root=document.createElement('div');document.body.append(root);app=createApp(defineComponent({setup:()=>()=>h(PublicProfile,{session:session.value as never})}));app.mount(root)}
function button(label:string){const b=[...root.querySelectorAll('button')].find(b=>b.textContent?.trim()===label);expect(b).toBeDefined();return b!}
async function enter(label:string,value:string){const i=root.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!;i.value=value;i.dispatchEvent(new Event('input',{bubbles:true}));await settle()}
beforeEach(()=>{host.native=true;host.invoke.mockReset();session.value={generation:7,connected:true,selected:{rid:7,serverId:'ns_300',name:'Fixture'},phase:'idle'}
 result={current:{...current},target:{rid:7,server:'ns_301'},name:'目标玩家',guild:'公会',level:80,power:'90071992547409931234567890',vip:null,partners:[{id:11,bid:1001,name:'展示伙伴',level:80,star:5,quality:3,awake:1,displaySources:['partner_list']}],detail:{target:{rid:7,server:'ns_301'},partnerId:11,bid:1001,level:80,star:5,power:'4294967295',attributes:[{key:'crit_rate',name:'暴擊率',raw:4294967295,text:'429496729.5%'}],equipment:[{category:'装备',position:1,id:99,bid:72001,name:'芯核'}],stars:null,starError:'此伙伴星神资料未返回'},totems:null,totemLevel:null,totemStatus:'公开资料未提供对方图腾信息'}
 search={current:{...current},nickname:'Test',fuzzy:true,serverFilter:null,nativeReturnedCount:1,returnedCount:1,filteredOut:0,candidates:[{target:{rid:7,server:'ns_301'},name:'目标玩家',level:80,power:'90071992547409931234567890',sources:['昵称搜索']}],sources:[{name:'昵称搜索',ok:true,returned:1,error:null},{name:'跨服战力榜',ok:false,returned:0,error:'战力榜类型不符'}]}
 host.invoke.mockImplementation(async(command:string)=>{if(command==='public_profile_catalog')return{current:{...current},channel:'gjx',servers:[{id:'ns_300',name:'本服'},{id:'ns_301',name:'目标服'}]};if(command==='public_profile_query')return JSON.parse(JSON.stringify(result));if(command==='public_nickname_search')return search;if(command==='stop_foreground_request')return true;throw new Error(command)})
})
afterEach(()=>{app?.unmount();app=undefined;root?.remove()})
describe('native public profile normal controls',()=>{
 it('uses getRandomValues on WebViews without randomUUID and stops only that nickname search',async()=>{
  const platform=globalThis.crypto
  vi.stubGlobal('crypto',{getRandomValues:platform.getRandomValues.bind(platform)})
  try{
   mount();await settle();expect(root.textContent).not.toContain('停止公开查询')
   let done!:(value:PublicSearch)=>void
   host.invoke.mockImplementation(async(command:string)=>command==='public_nickname_search'?new Promise(resolve=>done=resolve):true)
   await enter('公开资料昵称','查找');button('找人').click();await settle()
   const issued=host.invoke.mock.calls.find(c=>c[0]==='public_nickname_search')![1].requestId
   expect(issued).toMatch(uuid);button('停止公开查询').click();await settle()
   expect(host.invoke.mock.calls.filter(c=>c[0]==='stop_foreground_request')).toEqual([['stop_foreground_request',{requestId:issued}]])
   done(search);await settle();expect(button('找人').disabled).toBe(false)
   expect(root.textContent).not.toContain('战力榜类型不符')
  }finally{vi.unstubAllGlobals()}
 })
 it('keeps current account identity separate from the inspected public target and preserves exact displayed numbers',async()=>{mount();await settle();await enter('公开资料区服','ns_301');button('查询玩家').click();await settle();expect(host.invoke.mock.calls.find(c=>c[0]==='public_profile_query')?.[1]).toEqual({requestId:expect.stringMatching(uuid),query:{current,target:{rid:7,server:'ns_301'}}});expect(root.textContent).toContain('目标玩家');expect(root.textContent).toContain('429496729.5%');expect(root.textContent).toContain('4294967295');expect(root.textContent).toContain('90,071,992,547,409,931,234,567,890');expect(root.textContent).toContain('VIP未公开');expect(root.textContent).toContain('此伙伴星神资料未返回');expect(host.invoke.mock.calls.every(c=>['public_profile_catalog','public_profile_query'].includes(c[0]))).toBe(true)})
 it('copies only the displayed player ID and ignores clipboard feedback after a role switch',async()=>{
  result.target.rid=4294967295
  if(result.detail)result.detail.target.rid=4294967295
  let finish!:()=>void
  const copy=()=>root.querySelector<HTMLButtonElement>('button[aria-label="复制玩家 RID"]')
  mount();await settle();expect(copy()).toBeNull()
  await enter('公开资料区服','ns_301');await enter('公开资料玩家ID','4294967295')
  button('查询玩家').click();await settle()
  const calls=host.invoke.mock.calls.length
  host.invoke.mockImplementationOnce(()=>new Promise<void>(resolve=>finish=resolve))
  copy()!.click()
  expect(host.invoke.mock.calls.slice(calls)).toEqual([['application_write_clipboard',{text:'4294967295'}]])
  session.value={...session.value,generation:8};await settle()
  finish();await settle()
  expect(copy()).toBeNull()
  expect(root.textContent).not.toContain('已复制 RID')
 })
 it('search shows partial native sources and opens the selected RID-server pair without rebinding',async()=>{mount();await settle();await enter('公开资料昵称','Test');button('找人').click();await settle();expect(root.textContent).toContain('战力榜类型不符');expect(root.textContent).toContain('90,071,992,547,409,931,234,567,890');button('查看玩家').click();await settle();expect(host.invoke.mock.calls.find(c=>c[0]==='public_profile_query')?.[1]).toEqual({requestId:expect.stringMatching(uuid),query:{current,target:{rid:7,server:'ns_301'}}});expect(host.invoke.mock.calls.some(c=>['query_login_roles','enter_login_role','edit_saved_account'].includes(c[0]))).toBe(false)})
 it('a mismatched profile reply cannot display another player detail',async()=>{result.target={rid:99,server:'ns_301'};mount();await settle();await enter('公开资料区服','ns_301');button('查询玩家').click();await settle();expect(root.textContent).toContain('公开资料回包不属于所选玩家');expect(root.querySelector('[aria-label="公开伙伴详细属性"]')).toBeNull()})
 it('a late response after the owning session changes is discarded',async()=>{let resolve!:(v:Profile)=>void;const wait=new Promise<Profile>(r=>resolve=r);host.invoke.mockImplementation(async(command:string)=>command==='public_profile_query'?wait:{current:{...current},channel:'gjx',servers:[]});mount();await settle();button('查询玩家').click();await settle();session.value={...session.value,generation:8};await settle();resolve(result);await settle();expect(root.textContent).not.toContain('目标玩家');expect(root.querySelector('[aria-label="公开伙伴详细属性"]')).toBeNull()})
 it('reloads the current channel catalog after a session switch during the previous catalog request',async()=>{let resolve!:(value:unknown)=>void;const first=new Promise<unknown>(r=>resolve=r);host.invoke.mockImplementation(async(command:string,args:{current?:typeof current})=>{if(command==='public_profile_catalog'){if(args.current?.generation===7)return first;return{current:args.current,channel:'new-channel',servers:[{id:'ns_301',name:'新角色区服'}]}}throw new Error(command)});mount();await settle();session.value={...session.value,generation:8,selected:{...session.value.selected,serverId:'ns_301'}};await settle();resolve({current:{...current},channel:'old-channel',servers:[{id:'ns_300',name:'旧角色区服'}]});await settle();expect(host.invoke.mock.calls.filter(c=>c[0]==='public_profile_catalog')).toHaveLength(2);expect(root.textContent).toContain('new-channel');expect(root.textContent).not.toContain('old-channel');expect(button('查询玩家').disabled).toBe(false)})
 it('stop uses the existing cancellation path once and never schedules a replay',async()=>{let resolve!:(v:Profile)=>void;const wait=new Promise<Profile>(r=>resolve=r);host.invoke.mockImplementation(async(command:string)=>command==='public_profile_query'?wait:command==='stop_foreground_request'?true:{current:{...current},channel:'gjx',servers:[]});mount();await settle();button('查询玩家').click();await settle();button('停止公开查询').click();await settle();resolve(result);await settle();expect(host.invoke.mock.calls.filter(c=>c[0]==='stop_foreground_request')).toHaveLength(1);expect(host.invoke.mock.calls.filter(c=>c[0]==='public_profile_query')).toHaveLength(1);expect(root.textContent).not.toContain('目标玩家')})
 it('browser mode performs no native query or login operation',async()=>{host.native=false;mount();await settle();expect(host.invoke).not.toHaveBeenCalled();expect(button('查询玩家').disabled).toBe(true)})
})
