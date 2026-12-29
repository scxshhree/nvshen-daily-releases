import { afterEach,beforeEach,expect,it,vi } from 'vitest'
import { createApp,defineComponent,h,nextTick,ref,type App } from 'vue'
import Editor from './components/ShopPlanEditor.vue'
import type { LoginSnapshot } from './types'
const host=vi.hoisted(()=>({native:true,invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>host.native,invoke:host.invoke}))
vi.mock('naive-ui',()=>({
  NButton:defineComponent({props:['disabled'],setup:(p,{slots})=>()=>h('button',{disabled:p.disabled},slots.default?.())}),
  NInput:defineComponent({props:['value','disabled'],emits:['update:value'],setup:(p,{emit})=>()=>h('input',{value:p.value,disabled:p.disabled,onInput:(e:Event)=>emit('update:value',(e.target as HTMLInputElement).value)})}),
  NSelect:defineComponent({props:['options','value','disabled'],emits:['update:value'],setup:(p,{emit})=>()=>h('select',{value:p.value,disabled:p.disabled,onChange:(e:Event)=>emit('update:value',p.options.find((o:{value:unknown})=>String(o.value)===(e.target as HTMLSelectElement).value)?.value)},p.options.map((o:{label:string;value:unknown;disabled?:boolean})=>h('option',{value:o.value,disabled:o.disabled},o.label)))}),
}))
const scope={generation:8,rid:123,serverId:'test-zone'},baseSession={generation:8,connected:true,selected:{rid:123,serverId:'test-zone',name:'测试',level:5}} as LoginSnapshot
const task=ref<'blackshop'|'exchange'>('blackshop'),draft=ref<Record<string,unknown>>({}),session=ref<LoginSnapshot|null>(null),rev=ref<string|null>('r'),blocked=ref(false),disabled=ref(false)
let app:App|undefined,root:HTMLDivElement
const patch=vi.fn(),busy=vi.fn(),next=async()=>{for(let i=0;i<5;i++){await Promise.resolve();await nextTick()}}
const item=(id:number,amount='1')=>({id,name:`道具${id}`,amount})
const row=(id:number,kind='item',owner=0,amount='1')=>({id,name:`条目${id}`,amount,kind,owner})
const offer=(id:number,owner=4,kind='shelf')=>({kind,id,owner,rewards:[item(50,'3')],currency:item(6,'9007199254740993'),locked:false,left:null as number|null,expiry:0})
let rows:ReturnType<typeof row>[], edited:ReturnType<typeof row>[], quotes:ReturnType<typeof offer>[]
const snapshot=()=>({current:scope,sources:[{ok:true,returned:quotes.length}],shopOffers:quotes,shopServerTime:1000})
const stub=async(c:string,a:{keyword?:string;query:{field:string;op:string;text:string}})=>{
  if(c==='shop_plan_edit') return a.query.op==='inspect'?{text:a.query.text,rows:a.query.text?rows:[]}:{text:'edited',rows:edited}
  if(c==='shop_item_search')return [item(50)]
  if(c==='shop_catalog_query')return snapshot()
  if(c==='stop_foreground_request')return true
  throw Error('unexpected')
}
beforeEach(()=>{host.native=true;host.invoke.mockReset().mockImplementation(stub);task.value='blackshop';rev.value='r';session.value=null;draft.value={};disabled.value=false;blocked.value=false;patch.mockReset();busy.mockReset();rows=[];edited=[];quotes=[]})
afterEach(()=>{app?.unmount();app=undefined;root?.remove();vi.restoreAllMocks()})
async function mount(){root=document.createElement('div');document.body.append(root);app=createApp(defineComponent({setup:()=>()=>h(Editor,{taskKey:task.value,draft:draft.value,session:session.value,revision:rev.value,disabled:disabled.value,queryBlocked:blocked.value,onPatch:patch,onBusy:busy})}));app.mount(root);await next()}
function button(label:string){return [...root.querySelectorAll<HTMLButtonElement>('button')].find(b=>b.textContent===label||b.getAttribute('aria-label')===label)!}
async function click(label:string){button(label).click();await next()}
async function input(label:string,val:string){const n=root.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!;n.value=val;n.dispatchEvent(new Event('input'));await next()}
async function pick(label:string,val:string){const n=root.querySelector<HTMLSelectElement>(`select[aria-label="${label}"]`)!;n.value=val;n.dispatchEvent(new Event('change'));await next()}
const lastEdit=()=>host.invoke.mock.calls.filter(x=>x[0]==='shop_plan_edit').at(-1)?.[1]?.query
it('inspects untouched blackshop raw text and edits/deletes off-line using just the item identity',async()=>{
  rows=[row(50)];edited=[row(50,'item',0,'3')];draft.value={items:' 050x1 ',auto:true,allow_diamond:true};await mount()
  expect(lastEdit()).toEqual({field:'blackshopItems',text:' 050x1 ',op:'inspect'});expect(patch).not.toHaveBeenCalled();expect(button('读取当前角色货架').disabled).toBe(true)
  await click('编辑 item:0:50');await input('计划份数','3');await click('应用到清单')
  expect(lastEdit()).toEqual({field:'blackshopItems',text:' 050x1 ',op:'put',id:50,amount:'3'});expect(patch.mock.calls).toEqual([[{items:'edited'}]])
  edited=[];await click('移除 item:0:50');expect(lastEdit()).toEqual({field:'blackshopItems',text:' 050x1 ',op:'remove',id:50})
  expect(host.invoke.mock.calls.every(c=>c[0]==='shop_plan_edit')).toBe(true);expect(draft.value.items).toBe(' 050x1 ')
})
it('searches on demand, clears a stale choice on new input and retains full u64 quantities in exchange keep',async()=>{
  task.value='exchange';edited=[row(50,'item',0,'18446744073709551615')];await mount();await click('货币保留额')
  await input('搜索道具名称或 ID','50');expect(host.invoke.mock.calls.some(c=>c[0]==='shop_item_search')).toBe(false)
  await click('搜索道具');expect(host.invoke.mock.calls.at(-1)).toEqual(['shop_item_search',{keyword:'50'}]);await pick('匹配道具','50')
  await input('搜索道具名称或 ID','51');expect(button('应用到清单')).toBeUndefined();await click('搜索道具');await pick('匹配道具','50')
  await input('保留数量','18446744073709551616');expect(button('应用到清单').disabled).toBe(true)
  await input('保留数量','18446744073709551615');await click('应用到清单')
  expect(lastEdit()).toEqual({field:'exchangeKeep',text:'',op:'put',id:50,amount:'18446744073709551615'});expect(patch.mock.calls).toEqual([[{keep:'edited'}]])
})
it('loads all alternate quotes for one item and applies the reward item, not a shelf slot or rounded price',async()=>{
  session.value=baseSession;draft.value={items:'50'};rows=[row(50)];edited=[row(50,'item',0,'2')];quotes=[offer(1),offer(2)];await mount();await click('读取当前角色货架')
  expect(host.invoke.mock.calls.at(-1)).toEqual(['shop_catalog_query',{requestId:expect.stringMatching(/^[a-f0-9-]{36}$/),query:{current:scope,shop:'blackshop'}}])
  expect(root.textContent).toContain('货位 1');expect(root.textContent).toContain('货位 2');expect(root.textContent).toContain('9007199254740993')
  await pick('当前货架商品','shelf:4:2');await input('计划份数','2');await click('应用到清单')
  expect(lastEdit()).toEqual({field:'blackshopItems',text:'50',op:'put',id:50,amount:'2'});expect(patch).toHaveBeenCalledOnce()
})
it('keeps exchange event and shelf identities separate; zero stock, locked and expired quotes cannot be selected',async()=>{
  task.value='exchange';session.value=baseSession;quotes=[offer(6),offer(6,4,'evt'),{...offer(7,4,'evt'),left:0},{...offer(8,4,'evt'),locked:true},{...offer(9,4,'evt'),expiry:999}];await mount();await click('读取当前角色货架')
  await pick('当前货架商品','shelf:4:6');await click('活动商品');expect(button('应用到清单')).toBeUndefined()
  for(const id of [7,8,9]){await pick('当前货架商品',`evt:4:${id}`);expect(button('应用到清单')).toBeUndefined()}
  await pick('当前货架商品','evt:4:6');edited=[row(6,'evt',4,'1')];await click('应用到清单')
  expect(lastEdit()).toEqual({field:'exchangeItems',op:'put',text:'',kind:'evt',owner:4,id:6,amount:'1'});expect(patch.mock.calls).toEqual([[{items:'edited'}]])
})
it('can edit and remove a saved exchange product offline without introducing a new exchange ID',async()=>{
  task.value='exchange';draft.value={items:'evt:12:6@2'};rows=[row(6,'evt',12,'2')];edited=[row(6,'evt',12,'3')];await mount()
  expect(root.querySelector('select')).toBeNull();expect(button('读取当前角色货架').disabled).toBe(true)
  await click('编辑 evt:12:6');await input('计划份数','3');await click('应用到清单')
  expect(lastEdit()).toMatchObject({kind:'evt',owner:12,id:6,amount:'3',text:'evt:12:6@2'})
  await click('移除 evt:12:6');expect(lastEdit()).toEqual({field:'exchangeItems',op:'remove',kind:'evt',owner:12,id:6,text:'evt:12:6@2'})
})
it('does not bypass a known locked offer through its existing row; removal remains available',async()=>{
  task.value='exchange';session.value=baseSession;draft.value={items:'evt:4:6*2'};rows=[row(6,'evt',4,'2')];quotes=[{...offer(6,4,'evt'),locked:true}]
  await mount();await click('读取当前角色货架');await click('编辑 evt:4:6');expect(button('应用到清单').disabled).toBe(true)
  await click('移除 evt:4:6');expect(lastEdit()).toMatchObject({op:'remove',kind:'evt',owner:4,id:6})
})
it.each(['scope','source','partial','returned','duplicate','shape','time'])('rejects %s problems without retaining prior quotes',async why=>{
  session.value=baseSession;quotes=[offer(1)];await mount();await click('读取当前角色货架');expect(root.querySelector('select')).not.toBeNull()
  const good=snapshot();host.invoke.mockResolvedValueOnce(why==='scope'?{...good,current:{...scope,generation:99}}:why==='source'?{...good,sources:[{ok:false,returned:1}]}:
    why==='partial'?{...good,sources:[]}:why==='returned'?{...good,sources:[{ok:true,returned:2}]}:why==='duplicate'?{...good,sources:[{ok:true,returned:2}],shopOffers:[offer(1),offer(1)]}:
    why==='shape'?{...good,shopOffers:[{...offer(1),owner:7}]}:{...good,shopOffers:[{...offer(1),expiry:2000}],shopServerTime:null})
  await click('读取当前角色货架');expect(root.querySelector('select')).toBeNull();expect(root.textContent).toContain('未取得当前角色的完整货架');expect(patch).not.toHaveBeenCalled()
})
it.each(['negative','emptyServer','noRole','blocked'])('does not request a catalog for %s',async why=>{
  session.value={...baseSession,generation:why==='negative'?-1:8,selected:why==='noRole'?null:{...baseSession.selected!,serverId:why==='emptyServer'?' ':scope.serverId}};blocked.value=why==='blocked'
  await mount();expect(button('读取当前角色货架').disabled).toBe(true);await click('读取当前角色货架');expect(host.invoke.mock.calls.some(c=>c[0]==='shop_catalog_query')).toBe(false)
})
it.each(['account','role','revision','draft','blocked','cancel','unmount'])('drops an in-flight catalog after %s changes',async why=>{
  session.value=baseSession;quotes=[offer(1)];let release!:(v:unknown)=>void
  host.invoke.mockImplementation((c,a)=>c==='shop_catalog_query'?new Promise(r=>release=r):stub(c,a));await mount();await click('读取当前角色货架')
  expect(busy.mock.calls.at(-1)).toEqual([true])
  if(why==='account')session.value={...baseSession,account:'different'}
  if(why==='role')session.value={...baseSession,selected:{...baseSession.selected!,rid:99}}
  if(why==='revision')rev.value='revision-changed'
  if(why==='draft')draft.value={items:'50'}
  if(why==='blocked')blocked.value=true
  if(why==='cancel')await click('停止查询')
  if(why==='unmount'){app!.unmount();app=undefined}
  await next();if(why!=='unmount')expect(busy.mock.calls.at(-1)).toEqual([true]);release(snapshot());await next()
  expect(root.querySelector('select')).toBeNull();expect(busy.mock.calls.at(-1)).toEqual([false]);expect(patch).not.toHaveBeenCalled()
})
it('rejects stale quantity edits after an offer expires before the draft codec returns',async()=>{
  let clock=100,release!:(v:unknown)=>void;vi.spyOn(performance,'now').mockImplementation(()=>clock)
  session.value=baseSession;quotes=[{...offer(1),expiry:1005,left:2}];await mount();await click('读取当前角色货架');await pick('当前货架商品','shelf:4:1')
  await input('计划份数','3');expect(button('应用到清单').disabled).toBe(true);await input('计划份数','2')
  host.invoke.mockImplementationOnce(()=>new Promise(r=>release=r));await click('应用到清单');clock+=6000;release({text:'50:2',rows:[row(50,'item',0,'2')]});await next()
  expect(patch).not.toHaveBeenCalled();expect(root.textContent).toContain('报价已失效')
})
it('drops late mutations or local search results on replaced source and never leaks invalid-input errors',async()=>{
  let release!:(v:unknown)=>void;rows=[row(50)];draft.value={items:'50'};await mount();await click('编辑 item:0:50')
  host.invoke.mockImplementationOnce(()=>new Promise(r=>release=r));await click('应用到清单');draft.value.items='replacement';await next();release({text:'wrong',rows:[]});await next();expect(patch).not.toHaveBeenCalled()
  await input('搜索道具名称或 ID','fi');host.invoke.mockImplementationOnce(()=>new Promise(r=>release=r));await click('搜索道具');await input('搜索道具名称或 ID','different');release([item(50)]);await next()
  expect(root.querySelector('select')).toBeNull();host.invoke.mockRejectedValueOnce('private-path');draft.value.items='bad';await next()
  expect(root.textContent).toContain('原清单格式未确认');expect(root.textContent).not.toContain('private-path');expect(patch).not.toHaveBeenCalled()
})
it('clears selected quotes after a loaded role changes, and handles confirmed empty catalogs',async()=>{
  task.value='exchange';session.value=baseSession;await mount();await click('读取当前角色货架');expect(root.textContent).toContain('当前没有商品')
  quotes=[offer(2)];await click('读取当前角色货架');await pick('当前货架商品','shelf:4:2');session.value={...baseSession,generation:10};await next()
  expect(button('应用到清单')).toBeUndefined();expect(root.querySelector('select')).toBeNull();expect(patch).not.toHaveBeenCalled()
})
it('does not invoke commands in a browser preview',async()=>{host.native=false;await mount();expect(root.querySelector('button')).toBeNull();expect(host.invoke).not.toHaveBeenCalled()})
